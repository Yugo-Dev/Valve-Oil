/// <reference types="vitest/config" />
import { build, defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { appendFileSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { gzipSync } from 'node:zlib'
import { fileURLToPath } from 'node:url'
import { messages } from './scripts/messages-plugin.ts'

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8'))
// The installer bundle passes the package version; local builds use package.json's.
const appVersion: string = process.env.VO_UI_VERSION || pkg.version
const statusTarget = process.env.VO_PRINTER || 'http://localhost:7125'

// The document language script, built once and again only when its sources change, not on every page load.
const languageSources = ['./src/i18n/document-language.ts', './src/i18n/preference.ts'].map((path) => fileURLToPath(new URL(path, import.meta.url)))
let languageScript: { key: string; code: Promise<string> } | null = null
function documentLanguageScript(): Promise<string> {
  const key = languageSources.map((path) => statSync(path).mtimeMs).join(':')
  if (languageScript?.key === key) return languageScript.code
  const code = buildDocumentLanguageScript()
  languageScript = { key, code }
  // A failed build is tried again on the next request instead of being kept.
  code.catch(() => languageScript?.code === code && (languageScript = null))
  return code
}

async function buildDocumentLanguageScript(): Promise<string> {
  const result = await build({
    configFile: false,
    logLevel: 'silent',
    build: {
      write: false,
      target: 'es2015',
      rolldownOptions: {
        input: languageSources[0],
        output: { format: 'iife' },
      },
    },
  })
  const bundles = Array.isArray(result) ? result : [result]
  const script = bundles.flatMap((bundle) => 'output' in bundle ? bundle.output : [])
    .find((file) => file.type === 'chunk' && file.isEntry)
  if (!script || script.type !== 'chunk') throw new Error('Document language script was not built')
  return script.code
}

// Another language's first part, or any language's rest (scripts/messages-plugin.ts), as its own chunk.
const messagesChunk = (id: string) => {
  const [lang, part] = /^\0vo-messages\/([a-z]+)\/(first|rest)$/.exec(id)?.slice(1) ?? []
  return lang ? `messages-${lang}${part === 'rest' ? '-rest' : ''}` : null
}

// Relative base so the build works from any sub-path the web server mounts it on.
export default defineConfig({
  base: './',
  plugins: [
    {
      // The version is set by index.html, which is never cached, and not compiled into the scripts. A release that
      // changes no UI code then renames no script, and open tabs keep every file they have cached.
      name: 'valve-oil-app-version',
      transformIndexHtml: () => [{ tag: 'script', children: `window.__APP_VERSION__ = ${JSON.stringify(appVersion)}`, injectTo: 'head-prepend' }],
    },
    {
      // A deferred module is too late: browsers can classify the empty shell before locales load.
      name: 'valve-oil-document-language',
      transformIndexHtml: {
        order: 'pre',
        async handler() {
          return [{ tag: 'script', attrs: { id: 'vo-document-language' }, children: await documentLanguageScript(), injectTo: 'head' }]
        },
      },
    },
    {
      // The chosen language's first page of messages and the Latin font start loading with the page, not after the app
      // has run or the stylesheet has been read. The document language script has already set the page's language.
      name: 'valve-oil-preload',
      apply: 'build',
      transformIndexHtml: {
        order: 'post',
        handler(_html, ctx) {
          const files = Object.values(ctx.bundle ?? {}).map((file) => file.fileName)
          const locales: Record<string, string> = {}
          for (const file of Object.values(ctx.bundle ?? {})) {
            const lang = file.type === 'chunk' && /^messages-([a-z]+)$/.exec(file.name)?.[1]
            if (lang) locales[lang] = `./${file.fileName}`
          }
          const cyrillic = files.find((name) => /\/montserrat-cyrillic-wght-normal-[^/]*\.woff2$/.test(name))
          if (cyrillic) locales['ru-font'] = `./${cyrillic}`
          // Hungarian's ő and ű are in Latin Extended-A.
          const extended = files.find((name) => /\/montserrat-latin-ext-wght-normal-[^/]*\.woff2$/.test(name))
          if (extended) locales['hu-font'] = `./${extended}`
          const latin = files.find((name) => /\/montserrat-latin-wght-normal-[^/]*\.woff2$/.test(name))
          if (!latin || !locales.es || !locales.hu || !locales.ru || !locales.zh || !cyrillic || !extended) {
            throw new Error('A preloaded file is missing from the build')
          }
          const script = `(function () {
  var files = ${JSON.stringify(locales)}, lang = document.documentElement.lang
  function link(rel, href, font) {
    var l = document.createElement('link')
    l.rel = rel
    l.href = href
    if (font) {
      l.as = 'font'
      l.type = 'font/woff2'
      l.crossOrigin = 'anonymous'
    }
    document.head.appendChild(l)
  }
  if (files[lang]) link('modulepreload', files[lang])
  if (files[lang + '-font']) link('preload', files[lang + '-font'], true)
})()`
          return [
            { tag: 'link', attrs: { rel: 'preload', href: `./${latin}`, as: 'font', type: 'font/woff2', crossorigin: '' }, injectTo: 'head' },
            { tag: 'script', attrs: { id: 'vo-preload' }, children: script, injectTo: 'head' },
          ]
        },
      },
    },
    messages(fileURLToPath(new URL('./src/i18n/locales', import.meta.url))),
    react(),
    tailwindcss(),
    {
      // version.json lets open tabs notice a newly installed build (src/lib/update-check.ts).
      name: 'valve-oil-version',
      generateBundle() {
        this.emitFile({ type: 'asset', fileName: 'version.json', source: JSON.stringify({ version: appVersion }) + '\n' })
      },
    },
    {
      // Vite lists the licenses of bundled scripts only. Montserrat arrives through CSS, and the SIL Open Font License
      // asks for its text to go with the font, so it's added to licenses.md here.
      name: 'valve-oil-font-license',
      apply: 'build',
      writeBundle(options) {
        const fontPkg = JSON.parse(readFileSync(new URL('./node_modules/@fontsource-variable/montserrat/package.json', import.meta.url), 'utf8'))
        const text = readFileSync(new URL('./node_modules/@fontsource-variable/montserrat/LICENSE', import.meta.url), 'utf8')
        appendFileSync(join(options.dir!, 'licenses.md'), `\n## ${fontPkg.name} - ${fontPkg.version} (${fontPkg.license})\n\nThe Montserrat typeface.\n\n\`\`\`\n${text.trim()}\n\`\`\`\n`)
      },
    },
    {
      // The printer's nginx has gzip_static on, so a .gz beside each script, stylesheet, page and JSON file, the public
      // ones included, spares the RK3308 compressing them on every request. gzipSync writes no timestamp, so the
      // archive stays reproducible.
      name: 'valve-oil-gzip',
      apply: 'build',
      writeBundle(options, bundle) {
        for (const file of [...Object.keys(bundle), ...readdirSync(fileURLToPath(new URL('./public', import.meta.url)))]) {
          if (!/\.(js|css|svg|html|json)$/.test(file)) continue
          const path = join(options.dir!, file)
          writeFileSync(`${path}.gz`, gzipSync(readFileSync(path), { level: 9 }))
        }
      },
    },
  ],
  server: {
    proxy: {
      // Valve Oil's status service, which the printer's nginx serves on the same origin as Valve Oil UI. VO_PRINTER
      // names the printer or fake Moonraker to send it to; Origin is rewritten to match, as the service refuses
      // cross-origin changes.
      '/vo-status': {
        target: statusTarget,
        changeOrigin: true,
        configure: (proxy) => proxy.on('proxyReq', (req) => req.getHeader('origin') && req.setHeader('origin', new URL(statusTarget).origin)),
      },
      // The touchscreen stream (vo-remote-screen), a websocket on the same origin.
      '/vo-remote-screen': { target: statusTarget, ws: true, changeOrigin: true },
      // The SSH console (vo-ssh-console), a websocket on the same origin. Origin is rewritten to match, as the service
      // refuses other origins.
      '/vo-ssh-console': {
        target: statusTarget,
        ws: true,
        changeOrigin: true,
        configure: (proxy) => proxy.on('proxyReqWs', (req) => req.getHeader('origin') && req.setHeader('origin', new URL(statusTarget).origin)),
      },
      // Valve Oil's add-ons service, on the same origin and with the same cross-origin rule.
      '/vo-addons': {
        target: statusTarget,
        changeOrigin: true,
        configure: (proxy) => proxy.on('proxyReq', (req) => req.getHeader('origin') && req.setHeader('origin', new URL(statusTarget).origin)),
      },
      // Valve Oil's filament library (vo-services filaments), likewise.
      '/vo-filaments': {
        target: statusTarget,
        changeOrigin: true,
        configure: (proxy) => proxy.on('proxyReq', (req) => req.getHeader('origin') && req.setHeader('origin', new URL(statusTarget).origin)),
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: false,
    chunkSizeWarningLimit: 800,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            // React changes only when its package does, so its chunk keeps its name across releases.
            { name: 'react', test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/, priority: 30 },
            // lucide's shared code, which every icon imports, so an icon's chunk doesn't follow the app's.
            { name: 'lucide', test: /[\\/]node_modules[\\/]lucide-react[\\/]dist[\\/]esm[\\/](?!icons[\\/])/, priority: 25 },
            { name: (id) => messagesChunk(id), debugName: 'messages', priority: 10 },
          ],
        },
      },
    },
    // Licenses of the bundled npm packages (React, lucide), shipped with the build.
    license: { fileName: 'licenses.md' },
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.{ts,tsx}'],
  },
})
