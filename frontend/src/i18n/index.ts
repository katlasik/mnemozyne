import i18n from "i18next";
import { initReactI18next } from "react-i18next";

import pl from "./locales/pl.json";
import speechPl from "./locales/speech.pl.json";

/** The app is Polish only: UI, questions, the Piper voice and the judge. */
export const resources = {
  pl: { translation: pl, speech: speechPl },
} as const;

i18n.use(initReactI18next).init({
  resources,
  lng: "pl",
  interpolation: { escapeValue: false }, // React escapes
});

/** Translator for lines spoken aloud (the `speech` namespace). */
export const speechT = i18n.getFixedT("pl", "speech");

export default i18n;
