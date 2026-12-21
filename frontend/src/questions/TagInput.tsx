// Tags as chips: typing a tag and pressing Enter or a comma adds it, × removes it.

import { useState } from "react";
import { useTranslation } from "react-i18next";

/** The datalist with the tags in use, rendered once by QuestionsPage. */
export const TAG_LIST_ID = "tag-list";
/** The server's limit; a longer tag is refused with a 400. */
export const MAX_TAG_CHARS = 40;

/** Adds the comma-separated tags in `typed`, trimmed, skipping empty ones and those already there. */
export function addTags(tags: string[], typed: string): string[] {
  const next = [...tags];
  for (const part of typed.split(",")) {
    const tag = part.trim();
    if (tag && !next.includes(tag)) next.push(tag);
  }
  return next;
}

export const removeTag = (tags: string[], tag: string) => tags.filter((t) => t !== tag);

export function TagInput({ tags, onChange }: { tags: string[]; onChange: (tags: string[]) => void }) {
  const { t } = useTranslation();
  const [text, setText] = useState("");

  function commit(typed: string) {
    onChange(addTags(tags, typed));
    setText("");
  }

  return (
    <div className="tag-input">
      {tags.map((tag) => (
        <span key={tag} className="tag">
          {tag}
          <button
            type="button"
            aria-label={t("questions.form.removeTag", { tag })}
            onClick={() => onChange(removeTag(tags, tag))}
          >
            ×
          </button>
        </span>
      ))}
      <input
        list={TAG_LIST_ID}
        value={text}
        placeholder={t("questions.form.tags")}
        aria-label={t("questions.form.tags")}
        autoComplete="off"
        onChange={(e) => {
          const value = e.target.value;
          const lastComma = value.lastIndexOf(",");
          if (lastComma < 0) return setText(value);
          onChange(addTags(tags, value.slice(0, lastComma)));
          setText(value.slice(lastComma + 1));
        }}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || !text.trim()) return; // Enter on an empty field saves the form
          e.preventDefault();
          commit(text);
        }}
        onBlur={() => {
          if (text.trim()) commit(text); // a tag typed but not yet added is kept when Save is clicked
        }}
      />
    </div>
  );
}
