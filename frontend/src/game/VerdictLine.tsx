import { useTranslation } from "react-i18next";

import { withoutHints } from "../hints";
import type { Verdict } from "./engine";

/** The verdict on the last answer, under the question. */
export function VerdictLine({ verdict }: { verdict: Verdict }) {
  const { t } = useTranslation();
  if (!verdict) return <div className="verdict" />;
  switch (verdict.kind) {
    case "good":
      return <div className="verdict good">{t("game.verdict.good")}</div>;
    case "bad":
      return (
        <div className="verdict bad">
          {withoutHints(verdict.explanation || t("game.verdict.bad", { expected: verdict.expected }))}
        </div>
      );
    case "error":
      return <div className="verdict bad">{t("game.verdict.error")}</div>;
  }
}
