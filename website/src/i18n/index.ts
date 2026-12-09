import { en, type Dict } from "./en";
import { ptBr } from "./pt-br";
import type { Locale } from "./locales";

const dictionaries: Record<Locale, Dict> = { en, "pt-br": ptBr };

export function getDict(locale: Locale): Dict {
  return dictionaries[locale];
}

export type { Dict };
