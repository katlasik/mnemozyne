import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";

import { logout } from "./account/api";
import { useSession } from "./account/session";
import { useTheme } from "./theme";

/**
 * Page header: a link back to the game (on the other pages), right-hand content, the theme button, the ranking
 * link (for everyone) and the account links.
 */
export function Header({ back = false, children }: { back?: boolean; children?: ReactNode }) {
  const { t } = useTranslation();
  return (
    <header>
      {back && (
        <Link className="back" to="/">
          {t("header.backToGame")}
        </Link>
      )}
      <div className="header-right">
        {children}
        <ThemeToggle />
        <Link className="account" to="/ranking">
          {t("header.ranking")}
        </Link>
        <Account />
      </div>
    </header>
  );
}

/** Shows the theme it switches to: ☀ on a dark page, ☾ on a light one. */
function ThemeToggle() {
  const { t } = useTranslation();
  const [theme, toggle] = useTheme();
  return (
    <button
      className="theme-toggle"
      type="button"
      aria-label={t(theme === "dark" ? "theme.toLight" : "theme.toDark")}
      onClick={toggle}
    >
      {theme === "dark" ? "☀" : "☾"}
    </button>
  );
}

function Account() {
  const { t } = useTranslation();
  const { user, setUser } = useSession();

  async function logOut() {
    try {
      await logout();
      setUser(null);
    } catch (e) {
      console.error(e);
    }
  }

  if (user === undefined) return null; // not known yet
  if (user === null) {
    return (
      <Link className="account" to="/login">
        {t("account.logIn")}
      </Link>
    );
  }
  return (
    <>
      <Link className="account" to="/profile">
        {user.name}
      </Link>
      <button className="secondary" type="button" onClick={() => void logOut()}>
        {t("account.logOut")}
      </button>
    </>
  );
}
