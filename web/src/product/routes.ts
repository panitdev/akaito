export type Route =
  | { kind: "open" }
  | { kind: "welcome" }
  | { kind: "issues" }
  | { kind: "inbox" }
  | { kind: "machines" }
  | { kind: "new" }
  | { kind: "settings"; departmentId: string }
  | { kind: "home"; departmentId: string }
  | { kind: "board"; departmentId: string }
  | { kind: "issue"; departmentId: string; issueId: string };

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

function isUuid(id: string) {
  return typeof id === "string" && uuid.test(id);
}

function match(kind: string, ids: string[]): Route | null {
  if (!ids.every(isUuid)) return null;
  switch (kind) {
    case "open":
    case "welcome":
    case "issues":
    case "inbox":
    case "machines":
    case "new":
      return ids.length === 0 ? { kind } : null;
    case "settings":
    case "home":
    case "board":
      return ids.length === 1 ? { kind, departmentId: ids[0] } : null;
    case "issue":
      return ids.length === 2
        ? { kind, departmentId: ids[0], issueId: ids[1] }
        : null;
    default:
      return null;
  }
}

export function parseHash(
  hash: string,
): { workspaceId: string; route: Route } | null {
  // Six parts suffice to detect an extra segment even in a very long hash.
  const [prefix, workspaceId, kind, ...ids] = hash.split("/", 6);
  if (prefix !== "#" || !isUuid(workspaceId)) return null;
  const route = match(kind, ids);
  return route ? { workspaceId, route } : null;
}

export function href(workspaceId: string, route: Route): string {
  const ids = [];
  if ("departmentId" in route) ids.push(route.departmentId);
  if ("issueId" in route) ids.push(route.issueId);
  if (!isUuid(workspaceId) || !match(route.kind, ids)) return "#";
  return ["#", workspaceId, route.kind, ...ids].join("/");
}
