import { WorkspaceProvider } from "./data";
import { DepartmentView } from "./home";
import { IssuePane } from "./issue";
import { Board, Lists } from "./lists";
import type { Account, Workspace } from "./model";
import type { Route } from "./routes";
import { Setup } from "./setup";
import { Shell } from "./shell";

type Props = {
  account: Account;
  workspace: Workspace;
  route: Route;
  paused: boolean;
  onSessionEnd: (reason: "changed" | null) => void;
  onSignOut: () => void;
};

export default function Product({
  account,
  workspace,
  route,
  paused,
  onSessionEnd,
  onSignOut,
}: Props) {
  return (
    <WorkspaceProvider
      identityId={account.identity_id}
      workspace={workspace}
      paused={paused}
      onSessionEnd={onSessionEnd}
    >
      <Shell route={route} account={account} onSignOut={onSignOut}>
        {(page, onMenu) => {
          switch (page.kind) {
            case "issues":
            case "inbox":
              return <Lists route={page} onMenu={onMenu} />;
            case "home":
            case "board":
            case "issue":
              return (
                <DepartmentView
                  key={page.departmentId}
                  route={page}
                  ownerName={account.name}
                  onMenu={onMenu}
                >
                  {(department) =>
                    page.kind === "issue" ? (
                      <IssuePane
                        key={page.issueId}
                        issueId={page.issueId}
                        departmentId={page.departmentId}
                        department={department}
                        onMenu={onMenu}
                      />
                    ) : (
                      <Board
                        key={page.kind}
                        departmentId={page.departmentId}
                        department={department}
                      />
                    )
                  }
                </DepartmentView>
              );
            default:
              return <Setup route={page} onMenu={onMenu} />;
          }
        }}
      </Shell>
    </WorkspaceProvider>
  );
}
