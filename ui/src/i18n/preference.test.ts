import { afterEach, expect, it, vi } from 'vitest'
import { browserLanguage } from './preference'

afterEach(() => vi.unstubAllGlobals())

it.each([
  [['zh-CN'], 'zh'],
  [['zh'], 'zh'],
  [['zh-SG'], 'zh'],
  [['zh-Hans-HK'], 'zh'],
  [['zh-TW', 'en-US'], 'en'],
  [['zh-HK'], 'en'],
  [['zh-Hant'], 'en'],
  [['zh-MO', 'ru-RU'], 'ru'],
  [['hu-HU'], 'hu'],
  [['ja-JP'], 'ja'],
  [['ja'], 'ja'],
])('starts a %j browser in %s', (languages, expected) => {
  vi.stubGlobal('navigator', { languages, language: languages[0] })
  expect(browserLanguage()).toBe(expected)
})
