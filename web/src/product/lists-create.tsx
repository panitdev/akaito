import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogTitle,
} from "@charlotte-ui/dialog";
import { Input } from "@charlotte-ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@charlotte-ui/select";
import { Textarea } from "@charlotte-ui/textarea";
import "./lists.css";
import { useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { Problem } from "../feedback";
import { language } from "../text";
import { useAction, useWorkspace } from "./data";
import type { Department } from "./model";
import { href } from "./routes";

const ko = language === "ko";
const title = ko ? "새 이슈" : "New issue";

type Draft = { departmentId: string; title: string; body: string };

export function useNewIssue(department?: Department, route?: string) {
  const { departments, workspace } = useWorkspace();
  const [opened, setOpened] = useState<{ route?: string } | null>(null);
  const trigger = useRef<Element | null>(null);
  const [heading, setHeading] = useState<HTMLHeadingElement | null>(null);
  if (opened && opened.route !== route) setOpened(null);
  useLayoutEffect(() => {
    if (!opened && !heading && trigger.current) {
      if (trigger.current instanceof HTMLElement)
        trigger.current.focus({ preventScroll: true });
      trigger.current = null;
    }
  }, [opened, heading]);
  function onNew() {
    if (!department && !departments.length)
      location.hash = href(workspace.id, { kind: "new" });
    else {
      trigger.current = document.activeElement;
      setOpened({ route });
    }
  }
  return {
    onNew,
    dialog: opened && (
      <NewIssue
        department={department}
        heading={setHeading}
        close={() => setOpened(null)}
      />
    ),
  };
}

function NewIssue({
  department,
  heading,
  close,
}: {
  department?: Department;
  heading: (node: HTMLHeadingElement | null) => void;
  close: () => void;
}) {
  const { departments, workspace } = useWorkspace();
  const action = useAction();
  // The dialog switches between a drawer and a modal on resize. Keep its
  // fields here, including the department chosen before the next index poll.
  const [draft, setDraft] = useState<Draft>(() => ({
    departmentId: (department ?? departments[0]).id,
    title: "",
    body: "",
  }));
  const [invalid, setInvalid] = useState<"title" | "body" | null>(null);
  const choices =
    department && !departments.some((d) => d.id === department.id)
      ? [department, ...departments]
      : departments;
  const selected = choices.find((d) => d.id === draft.departmentId);
  function change(open: boolean) {
    if (!open && !action.busy) close();
  }
  function edit(fields: Partial<Draft>) {
    if (action.busy) return;
    action.clearError();
    setInvalid(null);
    setDraft({ ...draft, ...fields });
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!selected || action.busy) return;
    const name = draft.title.replace(
      /^\p{White_Space}+|\p{White_Space}+$/gu,
      "",
    );
    const { body } = draft;
    const problem =
      !name ||
      Array.from(name).length > 240 ||
      /[\p{Cc}\p{Cs}\u2028\u2029]/u.test(draft.title)
        ? "title"
        : body.length > 32_768 ||
            Array.from(body).length > 16_384 ||
            /(?![\r\n\t])[\p{Cc}\p{Cs}]/u.test(body)
          ? "body"
          : null;
    if (problem) {
      setInvalid(problem);
      event.currentTarget
        .querySelector<HTMLElement>("#issue-" + problem)
        ?.focus();
      return;
    }
    const receipt = await action.submit({
      action: "create_issue",
      department_id: selected.id,
      title: name,
      body,
    });
    if (receipt?.issue_id) {
      close();
      location.hash = href(workspace.id, {
        kind: "issue",
        departmentId: receipt.department_id,
        issueId: receipt.issue_id,
        view: department?.id === selected.id ? "quick" : undefined,
      });
    }
  }

  return (
    <Dialog open onOpenChange={change} dismissible={!action.busy}>
      <DialogContent className="product new-issue" showCloseButton={false}>
        <DialogTitle ref={heading}>{title}</DialogTitle>
        <DialogDescription className="sr-only">
          {ko
            ? "작업을 시작하지 않고 이슈를 만듭니다."
            : "Create an open issue without starting work."}
        </DialogDescription>
        <form
          method="post"
          noValidate
          aria-busy={action.busy}
          onSubmit={submit}
        >
          <div className="field">
            <label htmlFor="issue-department">
              {ko ? "부서" : "Department"}
            </label>
            <Select
              value={selected?.id ?? ""}
              disabled={action.busy}
              onValueChange={(departmentId) =>
                departmentId && edit({ departmentId })
              }
            >
              <SelectTrigger id="issue-department">
                <SelectValue
                  placeholder={ko ? "부서 선택" : "Choose a department"}
                />
              </SelectTrigger>
              <SelectContent className="product">
                {choices.map((d) => (
                  <SelectItem key={d.id} value={d.id}>
                    <bdi>{d.name}</bdi>
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            {!selected && (
              <Problem>
                {ko
                  ? "사용 가능한 부서를 선택하세요."
                  : "Choose an available department."}
              </Problem>
            )}
          </div>
          <div className="field">
            <Input
              id="issue-title"
              label={ko ? "제목" : "Title"}
              autoFocus
              autoComplete="off"
              disabled={action.busy}
              value={draft.title}
              onChange={(title) => edit({ title })}
            />
            {invalid === "title" && (
              <Problem>
                {ko
                  ? "제어 문자 없이 제목을 한 줄로 1~240자까지 입력하세요."
                  : "Enter a title of 1–240 characters on one line without control characters."}
              </Problem>
            )}
          </div>
          <div className="field">
            <label htmlFor="issue-body">
              {ko ? "설명 (선택 사항)" : "Description (optional)"}
            </label>
            <Textarea
              id="issue-body"
              value={draft.body}
              disabled={action.busy}
              aria-invalid={invalid === "body"}
              onChange={(event) => edit({ body: event.target.value })}
            />
            {invalid === "body" && (
              <Problem>
                {ko
                  ? "설명은 16,384자까지 입력하세요. 제어 문자는 탭과 줄바꿈만 사용할 수 있습니다."
                  : "Use at most 16,384 characters. Only tabs and line breaks are allowed as control characters."}
              </Problem>
            )}
          </div>
          {action.error && <Problem>{action.error}</Problem>}
          <DialogFooter>
            <DialogClose asChild>
              <Button type="button" variant="outline" disabled={action.busy}>
                {ko ? "취소" : "Cancel"}
              </Button>
            </DialogClose>
            <Button type="submit" disabled={action.busy || !selected}>
              {action.busy
                ? ko
                  ? "만드는 중…"
                  : "Creating…"
                : ko
                  ? "이슈 만들기"
                  : "Create issue"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
