import { expect, test } from "@playwright/test";
import { href, parseHash, type Route } from "../src/product/routes";

const workspaceId = "2530ad24-122e-4712-a431-4b1601d2ef3e";
const departmentId = "79938bf2-3280-4cdb-a342-bac36ffabb7a";
const issueId = "5061ea76-d981-4b9d-a02a-c999493de506";
const root = `#/${workspaceId}`;

test("each screen round-trips through its canonical workspace link", () => {
  const cases: [Route, string][] = [
    [{ kind: "open" }, "open"],
    [{ kind: "welcome" }, "welcome"],
    [{ kind: "issues" }, "issues"],
    [{ kind: "inbox" }, "inbox"],
    [{ kind: "machines" }, "machines"],
    [{ kind: "new" }, "new"],
    [{ kind: "settings", departmentId }, `settings/${departmentId}`],
    [{ kind: "home", departmentId }, `home/${departmentId}`],
    [{ kind: "board", departmentId }, `board/${departmentId}`],
    [
      { kind: "issue", departmentId, issueId },
      `issue/${departmentId}/${issueId}`,
    ],
    [
      { kind: "issue", departmentId, issueId, view: "quick" },
      `home/${departmentId}/issue/${issueId}`,
    ],
    [
      { kind: "issue", departmentId, issueId, view: "log" },
      `issue/${departmentId}/${issueId}/log`,
    ],
  ];
  for (const [route, path] of cases) {
    const hash = href(workspaceId, route);
    expect(hash).toBe(`${root}/${path}`);
    expect(parseHash(hash)).toEqual({ workspaceId, route });
  }
});

test("empty, sample and malformed links fall back to account entry", () => {
  for (const hash of [
    "",
    "#",
    "#home",
    "#issue",
    root,
    `${root}/`,
    `${root}/open/`,
    `${root}/unknown`,
    `${root}/constructor`,
    `${root}/Issues`,
    `${root}/issues/${departmentId}`,
    `${root}/new/${departmentId}`,
    `${root}/settings`,
    `${root}/board//${departmentId}`,
    `${root}/home/${departmentId}/${issueId}`,
    `${root}/home/${departmentId}/issue/${issueId}/extra`,
    `${root}/home/${departmentId}/issue/bad`,
    `${root}/issue/${departmentId}/${issueId}/log/extra`,
    `${root}/issue/${departmentId}/${issueId}/more`,
    `${root}/issue/${departmentId}/bad/log`,
    `${root}/issue/${departmentId}`,
    `${root}/issue/${departmentId}/${issueId}/more/segments`,
    `${root}/machines?next=/open`,
    `${root}/inbox#open`,
    `${root}/%6fpen`,
    `/${workspaceId}/open`,
    `https://example.invalid/${root}/open`,
  ]) {
    expect(parseHash(hash), hash).toBeNull();
  }
});

test("links accept only canonical UUIDs in every ID position", () => {
  const issue: Route = { kind: "issue", departmentId, issueId };
  for (const id of [
    "",
    "개발",
    "BE-14",
    " .. ",
    "../open",
    "%2e%2e",
    workspaceId.toUpperCase(),
    workspaceId.replaceAll("-", ""),
    "g" + workspaceId.slice(1),
    workspaceId.slice(1),
    workspaceId + "\n",
    workspaceId + "?token",
    workspaceId + "%2fopen",
    workspaceId + "/open",
  ]) {
    expect(parseHash(`#/${id}/open`), id).toBeNull();
    expect(parseHash(`${root}/issue/${id}/${issueId}`), id).toBeNull();
    expect(parseHash(`${root}/issue/${departmentId}/${id}`), id).toBeNull();
    expect(href(id, issue)).toBe("#");
    expect(href(workspaceId, { ...issue, departmentId: id })).toBe("#");
    expect(href(workspaceId, { ...issue, issueId: id })).toBe("#");
  }
});
