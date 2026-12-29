import { animate, useReducedMotion } from "framer-motion";
import { quick } from "./motion";
import { Button } from "@charlotte-ui/button";
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { Loading, Problem } from "../feedback";
import { text } from "../text";
import { groupIssues } from "./adapt";
import { useWorkspace } from "./data";
import type { Account } from "./model";
import { href, type Route } from "./routes";
import { Frame } from "./view/frame";
import { t } from "./view/parts";
import "./shell.css";

type Props = {
  route: Route;
  account: Account;
  onSignOut: () => void;
  children: (
    route: Exclude<Route, { kind: "open" }>,
    from?: Route,
  ) => ReactNode;
};

const phone = matchMedia("(max-width: 820px)");
function subscribe(change: () => void) {
  phone.addEventListener("change", change);
  return () => phone.removeEventListener("change", change);
}

function visible(element: Element) {
  return (
    !element.closest("[inert]") &&
    element.checkVisibility({ visibilityProperty: true })
  );
}

export function Shell({ route, account, onSignOut, children }: Props) {
  const index = useWorkspace();
  const { workspace, departments, paused, loading, error, warning, refresh } =
    index;
  const small = useSyncExternalStore(subscribe, () => phone.matches);
  const [ready, setReady] = useState(false);
  if (!ready && !loading && !error) setReady(true);
  const current = href(workspace.id, route);
  const first = departments[0]?.id;
  const open = href(workspace.id, { kind: "open" });
  const room =
    route.kind === "home" ||
    route.kind === "board" ||
    (route.kind === "issue" && route.view === "quick");
  const list = route.kind === "open" && small && !!first;
  const showPage =
    route.kind !== "open" && (ready || room || route.kind === "issue");
  useEffect(() => {
    if (
      route.kind !== "open" ||
      list ||
      paused ||
      loading ||
      error ||
      location.hash !== current
    )
      return;
    location.replace(
      href(
        workspace.id,
        first ? { kind: "home", departmentId: first } : { kind: "welcome" },
      ),
    );
  }, [workspace.id, route.kind, list, current, first, paused, loading, error]);

  // Tab changes stay inside the full issue. Expanding a quick view adds
  // one level so Back leads to that view, then to the original room.
  const [nav, setNav] = useState<{
    hash: string;
    route: Route;
    origin?: Route;
    quick?: Route;
  }>({ hash: current, route });
  if (nav.hash !== current) {
    const previous = nav.route;
    const origin =
      previous.kind === "issue"
        ? nav.origin
        : previous.kind === "home" ||
            previous.kind === "board" ||
            previous.kind === "issues" ||
            previous.kind === "inbox" ||
            previous.kind === "open"
          ? previous
          : undefined;
    const quick =
      previous.kind === "issue" &&
      route.kind === "issue" &&
      previous.issueId === route.issueId &&
      route.view !== "quick"
        ? previous.view === "quick"
          ? previous
          : nav.quick
        : undefined;
    setNav({ hash: current, route, origin, quick });
  }
  const shell = useRef<HTMLDivElement>(null);
  const reduce = useReducedMotion();
  const page = room ? route.departmentId : route.kind;
  useLayoutEffect(() => {
    const main = shell.current?.querySelector("main");
    if (!main || reduce) return;
    const change = animate(main, { y: [6, 0], opacity: [0.7, 1] }, quick);
    return () => change.complete();
  }, [page, reduce, showPage]);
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

  const { rooms, needsYou, needsYouPartial } = groupIssues(index, { route });
  const names = account.workspaces.map((w) => w.name);
  const links = [
    {
      label: t("Machines", "머신"),
      href: href(workspace.id, { kind: "machines" }),
      current: route.kind === "machines",
    },
    ...account.workspaces.map(({ id, name }) => ({
      label:
        names.indexOf(name) !== names.lastIndexOf(name)
          ? name + " · " + id.slice(-8)
          : name,
      href: id === workspace.id ? current : href(id, { kind: "open" }),
      current: id === workspace.id,
    })),
    { label: t("Account and workspaces", "계정 및 워크스페이스"), href: "#" },
  ];
  const issues =
    route.kind === "issues" ||
    route.kind === "inbox" ||
    (route.kind === "issue" && !room);
  return (
    <div ref={shell} className="workspace-shell" inert={paused}>
      <Frame
        tab={
          issues
            ? "issues"
            : list || (room && (!small || rooms.some((r) => r.current)))
              ? "rooms"
              : null
        }
        roomsHref={open}
        issuesHref={href(workspace.id, { kind: "issues" })}
        newRoomHref={href(workspace.id, { kind: "new" })}
        rooms={rooms}
        needsYou={needsYou}
        needsYouPartial={needsYouPartial}
        warning={warning ?? undefined}
        account={{
          name: account.name,
          workspaceName: workspace.name,
          links,
          onSignOut,
        }}
      >
        {(error || (!showPage && !list)) && (
          <div className="workspace-feedback">
            {error ? (
              <>
                <Problem>{error}</Problem>
                <Button variant="outline" size="sm" onClick={refresh}>
                  {text.retry}
                </Button>
              </>
            ) : (
              <Loading>
                {t("Loading workspace…", "워크스페이스를 불러오는 중…")}
              </Loading>
            )}
          </div>
        )}
        {showPage && children(route, nav.quick ?? nav.origin)}
      </Frame>
    </div>
  );
}
