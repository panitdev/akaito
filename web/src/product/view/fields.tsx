import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogFooter,
  DialogTitle,
  DialogTrigger,
} from "@charlotte-ui/dialog";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@charlotte-ui/dropdown-menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@charlotte-ui/select";
import { Plus, Search, X } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { Problem } from "../../feedback";
import { statusLabel } from "../labels";
import { StatusGlyph } from "../shared";
import { Conditions } from "./conversation";
import { Avatar, IssueChoice, IssueLink, t } from "./parts";
import type { Field, LoadedIssuePageProps, Priority, Status } from "./types";

type Properties = LoadedIssuePageProps["properties"];

const statuses: Status[] = [
  "open",
  "in_progress",
  "in_review",
  "done",
  "canceled",
];
const priorities: Record<Priority, string> = {
  none: t("None", "없음"),
  urgent: t("Urgent", "긴급"),
  high: t("High", "높음"),
  medium: t("Medium", "보통"),
  low: t("Low", "낮음"),
};

// Text that is edited where it stands. It saves when the field is left, and
// keeps what was typed until the save succeeds.
export function EditableText({
  field,
  label,
  placeholder,
  multiline,
}: {
  field: Field<string>;
  label: string;
  placeholder?: string;
  multiline?: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const reverting = useRef(false);
  const { value, onChange, problem } = field;
  if (!onChange) return value || null;
  async function save() {
    if (reverting.current) {
      reverting.current = false;
      setDraft(null);
      return;
    }
    if (draft === null) return;
    const next = multiline ? draft.trimEnd() : draft.trim();
    if (next === value || (!multiline && !next)) return setDraft(null);
    // Keep anything typed while this was being saved.
    if (await onChange!(next)) setDraft((now) => (now === draft ? null : now));
  }
  return (
    <>
      <textarea
        className="v-edit"
        rows={1}
        aria-label={label}
        placeholder={placeholder}
        value={draft ?? value}
        onChange={({ target }) =>
          setDraft(
            multiline ? target.value : target.value.replace(/[\r\n]+/g, " "),
          )
        }
        onBlur={() => void save()}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          const leave =
            event.key === "Escape" ||
            (event.key === "Enter" &&
              (!multiline || event.metaKey || event.ctrlKey));
          if (!leave) return;
          event.preventDefault();
          reverting.current = event.key === "Escape";
          event.currentTarget.blur();
        }}
      />
      {problem && <Problem>{problem}</Problem>}
    </>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="v-prop">
      <dt className="v-quiet">{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

function Choice<T extends string>({
  field,
  label,
  options,
  show,
}: {
  field: Field<T>;
  label: string;
  options: T[];
  show: (value: T) => ReactNode;
}) {
  const [saving, setSaving] = useState(false);
  const { value, onChange, problem } = field;
  if (!onChange) return <span className="v-value">{show(value)}</span>;
  return (
    <>
      <Select
        value={value}
        disabled={saving}
        onValueChange={async (next) => {
          setSaving(true);
          await onChange(next as T);
          setSaving(false);
        }}
      >
        <SelectTrigger size="sm" className="v-choice" aria-label={label}>
          <SelectValue>
            <span className="v-value">{show(value)}</span>
          </SelectValue>
        </SelectTrigger>
        <SelectContent className="product v-choices">
          {options.map((option) => (
            <SelectItem key={option} value={option}>
              <span className="v-value">{show(option)}</span>
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      {problem && <Problem>{problem}</Problem>}
    </>
  );
}

function Labels({ labels }: { labels: NonNullable<Properties["labels"]> }) {
  const { value, known, onChange, problem } = labels;
  const [adding, setAdding] = useState(false);
  const [saving, setSaving] = useState(false);
  async function change(next: string[]) {
    setSaving(true);
    const saved = await onChange!(next);
    setSaving(false);
    return saved;
  }
  const all = [...new Set([...known, ...value])];
  return (
    <>
      <span className="v-tags">
        {value.map((label) => (
          <bdi key={label} className="v-tag">
            {label}
          </bdi>
        ))}
        {!value.length && !onChange && t("None", "없음")}
        {onChange && !adding && (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="ghost"
                size="icon-sm"
                disabled={saving}
                aria-label={t("Change labels", "라벨 바꾸기")}
              >
                <Plus aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent className="product" align="start">
              {all.map((label) => (
                <DropdownMenuCheckboxItem
                  key={label}
                  checked={value.includes(label)}
                  onCheckedChange={(on) =>
                    void change(
                      on
                        ? [...value, label]
                        : value.filter((other) => other !== label),
                    )
                  }
                >
                  {label}
                </DropdownMenuCheckboxItem>
              ))}
              <DropdownMenuItem onSelect={() => setAdding(true)}>
                {t("New label", "새 라벨")}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </span>
      {adding && (
        <form
          className="v-new-label"
          onSubmit={async (event) => {
            event.preventDefault();
            const name = String(
              new FormData(event.currentTarget).get("label"),
            ).trim();
            if (
              !name ||
              value.includes(name) ||
              (await change([...value, name]))
            )
              setAdding(false);
          }}
        >
          <input
            autoFocus
            name="label"
            autoComplete="off"
            disabled={saving}
            aria-label={t("New label", "새 라벨")}
            placeholder={t("New label", "새 라벨")}
            onKeyDown={(event) => {
              if (event.key === "Escape") setAdding(false);
            }}
          />
          <Button type="submit" variant="outline" size="sm" disabled={saving}>
            {t("Add", "더하기")}
          </Button>
        </form>
      )}
      {problem && <Problem>{problem}</Problem>}
    </>
  );
}

type Add = NonNullable<NonNullable<Properties["related"]>["add"]>;

function AddRelated({ add }: { add: Add }) {
  const [open, setOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  function show(next: boolean) {
    setOpen(next);
    if (!next) add.onQuery("");
  }
  const title = t("Add a related issue", "관련 이슈 더하기");
  const find = t("Find an issue", "이슈 찾기");
  return (
    <Dialog open={open} onOpenChange={show}>
      <DialogTrigger asChild>
        <Button variant="ghost" size="icon-sm" aria-label={title}>
          <Plus aria-hidden />
        </Button>
      </DialogTrigger>
      <DialogContent
        className="product v-picker"
        aria-describedby={undefined}
        showCloseButton={false}
      >
        <DialogTitle>{title}</DialogTitle>
        <label className="v-search">
          <Search size={16} aria-hidden />
          <input
            autoFocus
            type="search"
            value={add.query}
            onChange={(event) => add.onQuery(event.target.value)}
            aria-label={find}
            placeholder={find}
          />
        </label>
        <Conditions problem={add.problem} onRetry={add.onRetry} />
        <div className="v-picks">
          <ul>
            {add.found.map((issue) => (
              <li key={issue.id}>
                <IssueChoice
                  issue={issue}
                  disabled={saving}
                  onChoose={async () => {
                    setSaving(true);
                    const added = await add.onAdd(issue.id);
                    setSaving(false);
                    if (added) show(false);
                  }}
                />
              </li>
            ))}
          </ul>
          <p className="v-quiet" role="status">
            {add.loading
              ? t("Loading issues…", "이슈를 불러오고 있어요…")
              : !add.found.length && !add.problem
                ? t("No issues found.", "찾은 이슈가 없어요.")
                : add.partial
                  ? t(
                      "Type to find more issues.",
                      "이슈가 더 있어요. 검색해서 찾아 주세요.",
                    )
                  : null}
          </p>
        </div>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="outline">{t("Cancel", "취소")}</Button>
          </DialogClose>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

// The same rows beside the content and, on a narrow screen, under the title.
export function PropertyList({ properties }: { properties: Properties }) {
  const { status, priority, worker, labels, room, related, facts } = properties;
  return (
    <>
      <dl className="v-props">
        <Row label={t("Status", "상태")}>
          <Choice
            field={status}
            label={t("Status", "상태")}
            options={statuses}
            show={(value) => (
              <>
                <StatusGlyph status={value} decorative />
                {statusLabel(value)}
              </>
            )}
          />
        </Row>
        {priority && (
          <Row label={t("Priority", "우선순위")}>
            <Choice
              field={priority}
              label={t("Priority", "우선순위")}
              options={Object.keys(priorities) as Priority[]}
              show={(value) => priorities[value]}
            />
          </Row>
        )}
        <Row label={t("Worker", "작업자")}>
          <span className="v-value">
            {worker ? (
              <>
                <Avatar person={worker} size={22} />
                <bdi>{worker.name}</bdi>
              </>
            ) : (
              t("Nobody yet", "아직 없음")
            )}
          </span>
        </Row>
        {labels && (
          <Row label={t("Labels", "라벨")}>
            <Labels labels={labels} />
          </Row>
        )}
        <Row label={t("Room", "대화방")}>
          <a className="v-value v-link" href={room.href}>
            <bdi>{room.name}</bdi>
          </a>
        </Row>
        {facts.map((fact) => (
          <Row key={fact.label} label={fact.label}>
            <span className="v-value">
              <bdi>{fact.value}</bdi>
            </span>
          </Row>
        ))}
      </dl>
      {related && (!!related.items.length || related.add) && (
        <section className="v-related">
          <header className="v-line">
            <h3>{t("Related issues", "관련 이슈")}</h3>
            {related.add && <AddRelated add={related.add} />}
          </header>
          {related.items.map((issue) => (
            <div className="v-line" key={issue.id}>
              <IssueLink issue={issue} />
              {related.onRemove && (
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={t(
                    `Remove #${issue.number} from related issues`,
                    `관련 이슈에서 #${issue.number} 빼기`,
                  )}
                  onClick={() => related.onRemove!(issue.id)}
                >
                  <X aria-hidden />
                </Button>
              )}
            </div>
          ))}
          {related.problem && <Problem>{related.problem}</Problem>}
        </section>
      )}
    </>
  );
}
