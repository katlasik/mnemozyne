import "i18next";

import type pl from "./locales/pl.json";
import type speechPl from "./locales/speech.pl.json";

// Typed keys: a typo in t("…") or a missing key is a compile error.
declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "translation";
    resources: {
      translation: typeof pl;
      speech: typeof speechPl;
    };
  }
}
