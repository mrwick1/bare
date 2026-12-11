// The locales of `Intl` in bare, for every generator of `crates/intl`. The first is the default. The first 5 (English) have data
// for every constructor; the others have data for `Intl.DateTimeFormat`, `Intl.NumberFormat` and `Intl.PluralRules`.
// A locale needs the Gregorian calendar and Latin digits by default in Node's ICU (the generators check it).
export const ENGLISH = ["en-US", "en", "en-CA", "en-IN", "en-GB"];
export const OTHER = [
  "ar",
  "cs",
  "da",
  "de",
  "el",
  "es",
  "es-MX",
  "fi",
  "fr",
  "fr-CA",
  "he",
  "hi",
  "hu",
  "id",
  "it",
  "ja",
  "ko",
  "ms",
  "nb",
  "nl",
  "pl",
  "pt",
  "pt-PT",
  "ro",
  "ru",
  "sv",
  "tr",
  "uk",
  "vi",
  "zh",
  "zh-TW",
];
export const LOCALES = [...ENGLISH, ...OTHER];
