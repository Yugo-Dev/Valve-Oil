// Shared by the parser-time document script and the application's language selector.
export const LANGUAGES = [
  { code: 'en', name: 'English' },
  { code: 'es', name: 'Español' },
  { code: 'hu', name: 'Magyar' },
  { code: 'ja', name: '日本語' },
  { code: 'ru', name: 'Русский' },
  { code: 'zh', name: '简体中文' },
] as const
export type Lang = (typeof LANGUAGES)[number]['code']
/** A language picked in Settings, or `auto` to follow the browser. */
export type LangChoice = Lang | 'auto'

export const STORAGE_KEY = 'vo-language'
const isLang = (v: unknown): v is Lang => LANGUAGES.some((l) => l.code === v)

export function savedChoice(): LangChoice {
  try {
    const v = localStorage.getItem(STORAGE_KEY)
    return isLang(v) ? v : 'auto'
  } catch {
    return 'auto'
  }
}

/** Traditional Chinese, by its script or by a region that writes it, which the UI's Simplified Chinese doesn't serve. */
const isTraditionalChinese = (subtags: string[]) =>
  !subtags.includes('hans') && subtags.some((s) => s === 'hant' || s === 'tw' || s === 'hk' || s === 'mo')

/** The first of the browser's languages that the UI has, else English. */
export function browserLanguage(): Lang {
  const list = typeof navigator === 'undefined' ? [] : navigator.languages?.length ? navigator.languages : [navigator.language]
  for (const tag of list) {
    const [primary, ...rest] = tag?.toLowerCase().split('-') ?? []
    if (primary === 'zh' && isTraditionalChinese(rest)) continue
    if (isLang(primary)) return primary
  }
  return 'en'
}

export const resolveLanguage = (choice: LangChoice): Lang => choice === 'auto' ? browserLanguage() : choice

/** The printer's clock: 12- or 24-hour, or null before the printer has said, when the browser's own is used. */
export type ClockHours = 12 | 24 | null
/** The printer's clock as this browser last saw it, so a reload starts on it rather than on the browser's own. */
export const PRINTER_CLOCK_KEY = 'vo-printer-clock'
/** A per-browser clock an unreleased build kept; the printer's clock replaced it. */
const OLD_CLOCK_KEY = 'vo-clock'

export function savedClock(): ClockHours {
  try {
    localStorage.removeItem(OLD_CLOCK_KEY)
    const v = localStorage.getItem(PRINTER_CLOCK_KEY)
    return v === '12' ? 12 : v === '24' ? 24 : null
  } catch {
    return null
  }
}
