import { createContext, useContext, useState } from "react";

export type TextDraft = {
  text: string;
  problem?: string;
  discard: AbortController;
};
export type TextDrafts = Map<string, TextDraft>;
export const IssueDrafts = createContext<{
  workspace: string;
  drafts: TextDrafts;
  update: React.Dispatch<React.SetStateAction<TextDrafts>>;
} | null>(null);

export function useTextDraft(issue: string, field: "title" | "body") {
  const scope = useContext(IssueDrafts);
  // Standalone views in the preview have no signed-in account.
  const [local, setLocal] = useState<TextDraft>();
  const key = [scope?.workspace, issue, field].join("/");
  const draft = scope ? scope.drafts.get(key) : local;
  function change(next: TextDraft | undefined, expected?: TextDraft) {
    if (!scope)
      return setLocal((old) => (expected && old !== expected ? old : next));
    scope.update((old) => {
      if (expected && old.get(key) !== expected) return old;
      const copy = new Map(old);
      if (next) copy.set(key, next);
      else copy.delete(key);
      return copy;
    });
  }
  function edit(text: string) {
    change({ text, discard: draft?.discard ?? new AbortController() });
  }
  function discard() {
    draft?.discard.abort();
    change(undefined);
  }
  return { key, draft, edit, discard, change };
}
