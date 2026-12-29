import { WorkspaceProvider } from "./data";
import { DepartmentView } from "./home";
import { IssuePane } from "./issue";
import { Lists } from "./lists";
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
        {(page, from) => {
          switch (page.kind) {
            case "issues":
            case "inbox":
              return <Lists />;
            case "issue":
              if (page.view !== "quick")
                return (
                  <IssuePane key={page.issueId} route={page} from={from} />
                );
              return (
                <DepartmentView
                  key={page.departmentId}
                  route={page}
                  from={from}
                />
              );
            case "home":
            case "board":
              return <DepartmentView key={page.departmentId} route={page} />;
            default:
              return <Setup route={page} />;
          }
        }}
      </Shell>
    </WorkspaceProvider>
  );
}
