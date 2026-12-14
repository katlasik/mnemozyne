import i18n from "i18next";
import LanguageDetector from "i18next-browser-languagedetector";
import { initReactI18next } from "react-i18next";

import en from "./locales/en.json";
import pl from "./locales/pl.json";
import speechPl from "./locales/speech.pl.json";

export const LANGUAGES = ["pl", "en"] as const;
export type Language = (typeof LANGUAGES)[number];

/**
 * Everything the game says out loud is Polish whatever the UI language: the questions, the Piper
 * voice and the judge are all Polish. Those lines live in the Polish-only `speech` namespace.
 */
export const SPEECH_LANGUAGE = "pl-PL";

export const resources = {
  pl: { translation: pl, speech: speechPl },
  en: { translation: en },
} as const;

i18n
  .use(LanguageDetector)
  .use(initReactI18next)
  .init({
    resources,
    supportedLngs: LANGUAGES,
    nonExplicitSupportedLngs: true, // "en-GB" -> "en"
    load: "languageOnly",
    fallbackLng: "pl",
    interpolation: { escapeValue: false }, // React escapes
    detection: {
      order: ["querystring", "localStorage", "navigator"],
      lookupQuerystring: "lang",
      caches: ["localStorage"],
    },
  });

const syncDocumentLanguage = (lng: string) => {
  document.documentElement.lang = lng;
};
syncDocumentLanguage(i18n.resolvedLanguage ?? "pl");
i18n.on("languageChanged", syncDocumentLanguage);

/** Translator for spoken lines — always Polish, see SPEECH_LANGUAGE. */
export const speechT = i18n.getFixedT("pl", "speech");

export default i18n;
