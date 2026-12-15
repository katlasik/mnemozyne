import type { ReactNode } from "react";
import { Link } from "react-router-dom";

/** Page header: app name (linking home), an optional subtitle and right-hand content. */
export function Header({ subtitle, children }: { subtitle?: string; children?: ReactNode }) {
  return (
    <header>
      <h1>
        <Link to="/">Mnemozyne</Link>
        {subtitle && ` — ${subtitle}`}
      </h1>
      <div className="header-right">{children}</div>
    </header>
  );
}
