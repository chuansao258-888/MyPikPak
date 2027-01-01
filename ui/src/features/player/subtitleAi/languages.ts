import { formatLanguageName } from "../../../domain/format";

/** What Whisper large-v3-turbo hears (99 languages); the first row holds the most frequent ones. */
export const SOURCE_LANGUAGES: readonly string[] = [
  "ja", "en", "ko", "zh", "fr", "de", "es", "ru", "it", "pt", "th", "vi",
  "af", "am", "ar", "as", "az", "ba", "be", "bg", "bn", "bo", "br", "bs", "ca", "cs", "cy", "da",
  "el", "et", "eu", "fa", "fi", "fo", "gl", "gu", "ha", "haw", "he", "hi", "hr", "ht", "hu", "hy",
  "id", "is", "jw", "ka", "kk", "km", "kn", "la", "lb", "ln", "lo", "lt", "lv", "mg", "mi", "mk",
  "ml", "mn", "mr", "ms", "mt", "my", "ne", "nl", "nn", "no", "oc", "pa", "pl", "ps", "ro", "sa",
  "sd", "si", "sk", "sl", "sn", "so", "sq", "sr", "su", "sv", "sw", "ta", "te", "tg", "tk", "tl",
  "tr", "tt", "uk", "ur", "uz", "yi", "yo",
];

export const DEFAULT_TARGET_LANGUAGE = "zh";

/** Offered as 译成. Every code also becomes the tag of the file name (SAI-R6). */
export const TARGET_LANGUAGES: readonly string[] = [
  DEFAULT_TARGET_LANGUAGE, "zh-Hant", "yue", "en", "ja", "ko",
];

/** `zh` is the simplified script here, because `zh-Hant` stands beside it. */
export function targetLanguageName(code: string): string {
  return formatLanguageName(code === DEFAULT_TARGET_LANGUAGE ? "zh-Hans" : code);
}
