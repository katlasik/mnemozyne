import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { LANGUAGES } from "./i18n";

/** Page header: app name (linking home), an optional subtitle, right-hand content and the language switch. */
export function Header({ subtitle, children }: { subtitle?: string; children?: ReactNode }) {
  return (
    <header>
      <h1>
        <Link to="/">Mnemozyne</Link>
        {subtitle && ` — ${subtitle}`}
      </h1>
      <div className="header-right">
        {children}
        <LanguageSwitch />
      </div>
    </header>
  );
}

function LanguageSwitch() {
  const { t, i18n } = useTranslation();
  const current = i18n.resolvedLanguage;
  return (
    <div className="lang-switch" role="group" aria-label={t("language.label")}>
      {LANGUAGES.map((lng) => (
        <button
          key={lng}
          type="button"
          lang={lng}
          title={t(`language.${lng}`)}
          aria-pressed={current === lng}
          onClick={() => void i18n.changeLanguage(lng)}
        >
          {lng}
        </button>
      ))}
    </div>
  );
}
