// Strings the browser scripts need. Kept apart from the page dictionaries so
// the scripts don't ship every page's copy. The locale comes from
// <html data-locale>, set by Base.astro.
import { HTML_LANG, toLocale, type Locale } from "./locales";

const strings = {
  en: {
    version: "Version",
    beta: "Beta",
    stable: "Stable",
    noRelease: "No version has been published yet. You can build it from the source code today.",
    noReleaseMeta: "Not published yet. The button opens the releases page.",
    windowsNote: "Slipstream runs on Windows 10 and 11.",
    copied: "Copied to the clipboard.",
    copiedShort: "Copied",
    copyFailed: "Couldn't copy. Select the text and copy it instead.",
  },
  "pt-br": {
    version: "Versão",
    beta: "Beta",
    stable: "Estável",
    noRelease: "Nenhuma versão foi publicada ainda. Você já pode compilar a partir do código-fonte.",
    noReleaseMeta: "Ainda não publicado. O botão abre a página de versões.",
    windowsNote: "O Slipstream roda no Windows 10 e 11.",
    copied: "Copiado para a área de transferência.",
    copiedShort: "Copiado",
    copyFailed: "Não foi possível copiar. Selecione o texto e copie manualmente.",
  },
} satisfies Record<Locale, Record<string, string>>;

export function pageLocale(): Locale {
  return toLocale(document.documentElement.dataset.locale);
}

export function clientStrings(locale: Locale = pageLocale()) {
  return strings[locale];
}

/** The BCP 47 tag for Intl formatting, such as "pt-BR". */
export function intlTag(locale: Locale = pageLocale()): string {
  return HTML_LANG[locale];
}
