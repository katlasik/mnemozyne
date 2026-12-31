import { useTranslation } from "react-i18next";
import { wikipediaSearchUrl } from "./wikipedia";

/** A link to Polish Wikipedia for the article the language model named with a wrong answer's explanation. */
export function LearnMore({ article }: { article: string }) {
  const { t } = useTranslation();
  return (
    <a className="learn-more" href={wikipediaSearchUrl(article)} target="_blank" rel="noreferrer">
      {t("game.learnMore", { article })}
    </a>
  );
}
