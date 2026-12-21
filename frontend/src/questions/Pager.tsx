import { useTranslation } from "react-i18next";

/** Page numbers to show: first, last and two either side of the current one; `null` marks a gap. */
export function pageItems(page: number, lastPage: number): (number | null)[] {
  const pages = new Set([1, lastPage]);
  for (let p = page - 2; p <= page + 2; p++) if (p >= 1 && p <= lastPage) pages.add(p);
  const sorted = [...pages].sort((a, b) => a - b);
  const items: (number | null)[] = [];
  sorted.forEach((p, i) => {
    if (i > 0 && p - sorted[i - 1] > 1) items.push(null);
    items.push(p);
  });
  return items;
}

export function Pager({ page, lastPage, onChange }: { page: number; lastPage: number; onChange: (page: number) => void }) {
  const { t } = useTranslation();
  if (lastPage <= 1) return null;
  const go = (p: number) => {
    onChange(p);
    window.scrollTo(0, 0);
  };
  return (
    <nav className="pager">
      <button className="secondary" type="button" disabled={page <= 1} aria-label={t("questions.previousPage")} onClick={() => go(page - 1)}>
        ‹
      </button>
      {pageItems(page, lastPage).map((p, i) =>
        p === null ? (
          <span key={`gap${i}`}>…</span>
        ) : (
          <button
            key={p}
            className={`secondary${p === page ? " current" : ""}`}
            type="button"
            disabled={p === page}
            aria-current={p === page ? "page" : undefined}
            onClick={() => go(p)}
          >
            {p}
          </button>
        ),
      )}
      <button className="secondary" type="button" disabled={page >= lastPage} aria-label={t("questions.nextPage")} onClick={() => go(page + 1)}>
        ›
      </button>
    </nav>
  );
}
