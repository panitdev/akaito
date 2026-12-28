import { animate, useReducedMotion } from "framer-motion";
import { quick, travel } from "./motion";
import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@charlotte-ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@charlotte-ui/dropdown-menu";
import { Sidebar } from "@charlotte-ui/labs/sidebar";
import { Check, Inbox, Info, List, Monitor, Plus, X } from "lucide-react";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Loading, Problem } from "../feedback";
import { language, text } from "../text";
import { useWorkspace } from "./data";
import { issueState } from "./labels";
import type { Account } from "./model";
import { href, type Route } from "./routes";
import { ActorMark, MenuButton, StatusGlyph } from "./shared";
import "./shell.css";

type Props = {
  route: Route;
  account: Account;
  onSignOut: () => void;
  children: (
    route: Exclude<Route, { kind: "open" }>,
    onMenu: () => void,
  ) => ReactNode;
};

const ko = language === "ko";
const departmentsLabel = ko ? "부서" : "Departments";
const smallScreen = matchMedia("(max-width: 820px)");

function visible(element: Element) {
  return (
    !element.closest("[inert]") &&
    element.checkVisibility({ visibilityProperty: true })
  );
}

// Keep the menu item's single anchor intact when Charlotte maps its children.
function MenuLink({
  href,
  current,
  onSelect,
  children,
}: {
  href: string;
  current?: boolean;
  onSelect: () => void;
  children: ReactNode;
}) {
  return (
    <DropdownMenuItem asChild onSelect={onSelect}>
      <a href={href} aria-current={current || undefined}>
        {children}
      </a>
    </DropdownMenuItem>
  );
}

export function Shell({ route, account, onSignOut, children }: Props) {
  const {
    workspace,
    departments,
    issues,
    approvals,
    loading,
    error,
    paused,
    warning,
    partial,
    refresh,
  } = useWorkspace();
  const [small, setSmall] = useState(smallScreen.matches);
  const [drawer, setDrawer] = useState<{
    page: string;
    opener: Element | null;
  } | null>(null);
  const [drawerTitle, setDrawerTitle] = useState<HTMLHeadingElement | null>(
    null,
  );
  const opener = useRef<Element | null>(null);
  const workspaceButton = useRef<HTMLButtonElement>(null);
  // The provider keeps the last good index if a background refresh fails.
  const [ready, setReady] = useState(false);
  if (!ready && !loading && !error) setReady(true);

  const shell = useRef<HTMLDivElement>(null);
  const highlight = useRef<HTMLDivElement>(null);
  const reduce = useReducedMotion();
  const page =
    ["issue", "home"].includes(route.kind) && "departmentId" in route
      ? route.departmentId
      : route.kind;
  const current = href(workspace.id, route);
  const first = departments[0]?.id;
  useEffect(() => {
    if (
      route.kind === "open" &&
      !paused &&
      !loading &&
      !error &&
      location.hash === current
    ) {
      location.replace(
        href(
          workspace.id,
          first ? { kind: "home", departmentId: first } : { kind: "welcome" },
        ),
      );
    }
  }, [workspace.id, route.kind, current, first, paused, loading, error]);

  useLayoutEffect(() => {
    const resize = () => setSmall(smallScreen.matches);
    smallScreen.addEventListener("change", resize);
    return () => smallScreen.removeEventListener("change", resize);
  }, []);
  // The provider remounts on owner changes. Discard focus on route changes too.
  const restoreFocus = useRef<(() => void) | null>(null);
  useLayoutEffect(() => {
    restoreFocus.current = null;
  }, [current]);
  useLayoutEffect(() => {
    if (paused) return;
    restoreFocus.current?.();
    restoreFocus.current = null;
    return () => {
      const target = document.activeElement;
      if (!(target instanceof HTMLElement && target.closest(".product")))
        return;
      const field =
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement
          ? target
          : null;
      const start = field?.selectionStart;
      const end = field?.selectionEnd;
      const direction = field?.selectionDirection;
      const { scrollLeft, scrollTop } = target;
      restoreFocus.current = () => {
        if (!visible(target)) return;
        target.focus({ preventScroll: true });
        if (field && start != null && end != null)
          field.setSelectionRange(start, end, direction ?? undefined);
        target.scrollLeft = scrollLeft;
        target.scrollTop = scrollTop;
      };
    };
  }, [paused]);
  // Outside clicks and Escape would dismiss even a hidden dialog and lose its draft.
  useLayoutEffect(() => {
    if (!paused) return;
    function shield(event: Event) {
      // Let the verification controls receive clicks, including keyboard
      // activation. Keep pointer and focus events away from hidden dialogs.
      if (
        event.type === "click" &&
        event.target instanceof Element &&
        event.target.closest(".workspace-check")
      )
        return;
      // A portal can retain focus long enough for Enter to follow a hidden link.
      if (event.target instanceof Element && event.target.closest(".product"))
        event.preventDefault();
      event.stopPropagation();
    }
    window.addEventListener("focusin", shield, true);
    window.addEventListener("pointerdown", shield, true);
    window.addEventListener("keydown", shield, true);
    window.addEventListener("click", shield, true);
    return () => {
      window.removeEventListener("focusin", shield, true);
      window.removeEventListener("pointerdown", shield, true);
      window.removeEventListener("keydown", shield, true);
      window.removeEventListener("click", shield, true);
    };
  }, [paused]);
  if (drawer && (!small || current !== drawer.page)) setDrawer(null);
  // Charlotte can keep the modal mounted during its exit animation.
  useEffect(() => {
    if (drawer) opener.current = drawer.opener;
    if (drawer || drawerTitle || !opener.current) return;
    let target = small ? opener.current : workspaceButton.current;
    // Loading or navigation may have replaced the original menu button.
    if (small && target && !visible(target)) {
      const buttons = document.querySelectorAll(
        ".workspace-shell button.only-small",
      );
      target =
        [...buttons].find(
          (button) =>
            button.ariaLabel === opener.current?.ariaLabel && visible(button),
        ) ?? null;
    }
    opener.current = null;
    if (target instanceof HTMLElement) target.focus({ preventScroll: true });
  }, [small, drawer, drawerTitle]);

  function onMenu() {
    if (small && !paused)
      setDrawer({ page: current, opener: document.activeElement });
  }

  const close = () => setDrawer(null);
  const count =
    approvals.length +
    issues.filter((issue) => issueState(issue) === "in_review").length;
  const lowerBound = partial.issues || partial.approvals;
  const names = new Map<string, number>();
  for (const { name } of account.workspaces)
    names.set(name, (names.get(name) ?? 0) + 1);
  useLayoutEffect(() => {
    const marker = highlight.current;
    const row = marker?.parentElement?.querySelector<HTMLElement>(
      "[data-sidebar-row]:has([aria-current])",
    );
    if (!marker) return;
    if (!row) {
      marker.hidden = true;
      return;
    }
    const y =
      row.getBoundingClientRect().top -
      marker.parentElement!.getBoundingClientRect().top +
      marker.parentElement!.scrollTop;
    const immediate = marker.hidden || reduce;
    marker.hidden = false;
    const slide = animate(
      marker,
      { y },
      { ...(immediate ? { duration: 0 } : travel) },
    );
    return () => slide.stop();
  }, [current, departments, reduce, small, drawer]);
  useLayoutEffect(() => {
    const main = shell.current?.querySelector("main");
    if (!main || reduce) return;
    const change = animate(main, { y: [6, 0], opacity: [0.7, 1] }, quick);
    return () => {
      change.complete();
    };
  }, [page, reduce]);
  const nav = (
    <aside className="workspace-side">
      <div aria-hidden hidden ref={highlight} className="selection" />
      <div className="workspace-head">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              autoFocus={small}
              ref={workspaceButton}
              aria-label={workspace.name}
              title={workspace.name}
            >
              <span className="row">
                <bdi className="grow cut">{workspace.name}</bdi>
                <ActorMark
                  actor={{
                    kind: "human",
                    name: account.name,
                    department_id: null,
                  }}
                  small
                />
              </span>
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent className="product workspace-menu" align="start">
            <DropdownMenuLabel>
              <bdi>{account.name}</bdi>
            </DropdownMenuLabel>
            {account.workspaces.map(({ id, name }) => (
              <MenuLink
                key={id}
                onSelect={close}
                href={
                  id === workspace.id ? current : href(id, { kind: "open" })
                }
                current={id === workspace.id}
              >
                <bdi>{name}</bdi>
                {names.get(name)! > 1 && <code>{id.slice(-8)}</code>}
                {id === workspace.id && (
                  <Check aria-label={text.currentWorkspace} />
                )}
              </MenuLink>
            ))}
            <DropdownMenuSeparator />
            <MenuLink href="#" onSelect={close}>
              {ko ? "계정 및 워크스페이스" : "Account and workspaces"}
            </MenuLink>
            <DropdownMenuItem onSelect={onSignOut}>
              {text.signOut}
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        {small && (
          <DialogClose asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={ko ? "탐색 메뉴 닫기" : "Close navigation"}
            >
              <X aria-hidden />
            </Button>
          </DialogClose>
        )}
      </div>
      <Sidebar
        ariaLabel={ko ? "기본 탐색" : "Main"}
        panelClassName="workspace-links"
        sections={[
          {
            items: [
              {
                icon: Inbox,
                label: ko ? "확인 필요" : "Needs you",
                href: href(workspace.id, { kind: "inbox" }),
                active: route.kind === "inbox",
                onClick: close,
                badge: (count > 0 || lowerBound) && (
                  <span className="num workspace-count">
                    {count}
                    {lowerBound && "+"}
                  </span>
                ),
              },
              {
                icon: List,
                label: ko ? "모든 이슈" : "All issues",
                href: href(workspace.id, { kind: "issues" }),
                active: route.kind === "issues",
                onClick: close,
              },
              {
                icon: Monitor,
                label: ko ? "머신" : "Machines",
                href: href(workspace.id, { kind: "machines" }),
                active: route.kind === "machines",
                onClick: close,
              },
            ],
          },
        ]}
      />
      <h3>
        {departmentsLabel}
        <Button variant="ghost" size="icon-sm" asChild>
          <a
            href={href(workspace.id, { kind: "new" })}
            aria-label={ko ? "새 부서" : "New department"}
            onClick={close}
          >
            <Plus aria-hidden />
          </a>
        </Button>
      </h3>
      {departments.length > 0 ? (
        <Sidebar
          ariaLabel={departmentsLabel}
          panelClassName="workspace-links workspace-departments"
          sections={[
            {
              // An omitted label makes Sidebar key this section by all item IDs.
              label: "",
              items: departments.map(
                ({ id, name, coordinator, name_overridden, active_runs }) => ({
                  id,
                  label: name,
                  href: href(workspace.id, { kind: "home", departmentId: id }),
                  active: "departmentId" in route && route.departmentId === id,
                  onClick: close,
                  badge: (
                    <>
                      <ActorMark actor={coordinator} small />
                      {name_overridden && (
                        <span className="mut cut" title={coordinator.name}>
                          · <bdi>{coordinator.name}</bdi>
                        </span>
                      )}
                      {active_runs > 0 && (
                        <span className="num mut workspace-live">
                          <StatusGlyph status="running" />
                          {active_runs}
                        </span>
                      )}
                    </>
                  ),
                }),
              ),
            },
          ]}
        />
      ) : (
        ready && <p className="mut sm">{ko ? "아직 없음" : "None yet"}</p>
      )}
    </aside>
  );

  // Keep chat mounted across its board and issues while workspace lists load.
  const showPage =
    route.kind === "issue" ||
    route.kind === "home" ||
    route.kind === "board" ||
    (ready && route.kind !== "open");
  return (
    <div ref={shell} className="product workspace-shell" inert={paused}>
      {small ? (
        <Dialog direction="left" open={!!drawer} onOpenChange={close}>
          <DialogContent
            className="product workspace-drawer"
            drawerContentClassName="product workspace-drawer"
            showCloseButton={false}
          >
            <DialogTitle ref={setDrawerTitle} className="sr-only cut">
              {ko ? "탐색 메뉴" : "Navigation"}
            </DialogTitle>
            <DialogDescription className="sr-only cut">
              {workspace.name}
            </DialogDescription>
            {nav}
          </DialogContent>
        </Dialog>
      ) : (
        nav
      )}
      {(!showPage || error || warning) && (
        <div className="workspace-feedback">
          {!showPage && <MenuButton onMenu={onMenu} />}
          {error ? (
            <>
              <Problem>{error}</Problem>
              <Button variant="outline" size="sm" onClick={refresh}>
                {text.retry}
              </Button>
            </>
          ) : (
            !showPage && (
              <Loading>
                {ko ? "워크스페이스를 불러오는 중…" : "Loading workspace…"}
              </Loading>
            )
          )}
          {warning && (
            <p role="status" className="row mut sm">
              <Info aria-hidden size={16} />
              {warning}
            </p>
          )}
        </div>
      )}
      {showPage && children(route, onMenu)}
    </div>
  );
}
