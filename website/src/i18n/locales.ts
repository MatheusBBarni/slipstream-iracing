// Site languages. English is the default and has no URL prefix; every other
// locale lives under /<locale>/. Keep in step with `i18n` in astro.config.mjs.
export const LOCALES = ["en", "pt-br"] as const;
export type Locale = (typeof LOCALES)[number];
export const DEFAULT_LOCALE: Locale = "en";

/** BCP 47 tags for <html lang>, hreflang and Intl formatting. */
export const HTML_LANG: Record<Locale, string> = { en: "en", "pt-br": "pt-BR" };

/** Each language's name in that language, for the switcher. */
export const LOCALE_NAMES: Record<Locale, string> = { en: "English", "pt-br": "Português (Brasil)" };
export const LOCALE_SHORT: Record<Locale, string> = { en: "EN", "pt-br": "PT" };

export function toLocale(value: string | undefined): Locale {
  return (LOCALES as readonly string[]).includes(value ?? "") ? (value as Locale) : DEFAULT_LOCALE;
}

/** `/guides/x` in `locale`: `/guides/x` for English, `/pt-br/guides/x` otherwise. */
export function localizePath(path: string, locale: Locale): string {
  const clean = path.startsWith("/") ? path : `/${path}`;
  if (locale === DEFAULT_LOCALE) return clean;
  return clean === "/" ? `/${locale}/` : `/${locale}${clean}`;
}

/** The locale-free path of a URL path: `/pt-br/guides/x` becomes `/guides/x`. */
export function stripLocale(pathname: string): string {
  for (const locale of LOCALES) {
    if (locale === DEFAULT_LOCALE) continue;
    if (pathname === `/${locale}` || pathname.startsWith(`/${locale}/`)) {
      return pathname.slice(locale.length + 1) || "/";
    }
  }
  return pathname;
}
