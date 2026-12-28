import { Button } from "@charlotte-ui/button";
import { Input } from "@charlotte-ui/input";
import {
  AuthController,
  AuthRoot,
  useAuth,
  useAuthController,
} from "@pyratite/auth-react";
import { PyratiteClient, PyratiteError, type Session } from "@pyratite/client";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { Loading, Problem, useDelayed } from "./feedback";
import { text } from "./text";
import { Wordmark } from "./wordmark";

// A failed module may be cached for the document's lifetime. Reload the same
// link only on request, without exposing the account or retrying a write.
export function unavailableScreen() {
  return {
    default: function Reload() {
      return (
        <main className="auth">
          <Problem>{text.loadError}</Problem>
          <Button onClick={() => location.reload()}>{text.retry}</Button>
        </main>
      );
    },
  };
}

const WorkspaceEntry = lazy(() =>
  import("./workspace").catch(unavailableScreen),
);

const client = new PyratiteClient({
  baseUrl: `${location.origin}/auth`,
  fetch: (url, options) =>
    fetch(url, {
      ...options,
      cache: "no-store",
      redirect: "error",
      signal: AbortSignal.timeout(20_000),
    }),
});

type Step = "username" | "identifier" | "register" | "password" | "totp";

function errorText(error: unknown, step: Step = "identifier") {
  if (error instanceof PyratiteError) {
    switch (error.code) {
      case "invalid_credentials":
        return step === "totp" ? text.invalidCode : text.invalidCredentials;
      case "validation_error":
        return {
          username: text.usernameHint,
          identifier: text.invalidIdentifier,
          register: text.passwordHint,
          password: text.invalidCredentials,
          totp: text.codeHint,
        }[step];
      case "username_taken":
        return text.taken;
      case "signup_not_allowed":
        return text.closed;
      case "rate_limited":
        return text.limited;
      case "identity_disabled":
        return text.disabled;
    }
  }
  return text.unavailable;
}

function useErrorFocus(error: unknown) {
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    if (error) form.current?.querySelector("input")?.focus();
  }, [error]);
  return form;
}

function Identify({ open }: { open: boolean }) {
  const controller = useAuthController();
  const { registration, busy, error } = useAuth();
  const [mode, setMode] = useState<"login" | "loading" | "signup" | "failed">(
    "login",
  );
  const [value, setValue] = useState("");
  const [submitted, setSubmitted] = useState(false);

  useEffect(() => {
    if (open) void controller.loadRegistration();
  }, [controller, open]);

  const creating = mode === "signup";
  const loading = useDelayed(busy);
  const switching = useDelayed(mode === "loading");
  const pending = busy || mode === "loading";
  const name = value.trim();
  const invalidSlug = creating && /(^-|--|-$)/.test(name);
  let problem = mode === "failed" ? text.policyError : null;
  if (submitted && error)
    problem = errorText(error, creating ? "username" : "identifier");
  if (submitted && invalidSlug) problem = text.usernameHint;
  const form = useErrorFocus(problem);

  async function switchMode() {
    setSubmitted(false);
    if (creating) {
      setMode("login");
    } else {
      setMode("loading");
      const info = await controller.loadRegistration();
      if (!info) {
        setMode("failed");
        return;
      }
      setMode(info.enabled ? "signup" : "login");
    }
    setValue("");
  }

  return (
    <>
      <h1>{creating ? text.registerTitle : text.signInTitle}</h1>
      <form
        ref={form}
        method="post"
        aria-busy={pending}
        onSubmit={(event) => {
          event.preventDefault();
          if (pending || !name) return;
          setSubmitted(true);
          if (invalidSlug) return;
          if (creating) void controller.identifyRegistration(name);
          else void controller.identify(name);
        }}
      >
        <div>
          <Input
            key={mode}
            id="identifier"
            value={value}
            onChange={setValue}
            label={creating ? text.username : text.identifier}
            autoComplete="username"
            autoFocus={creating}
            disabled={pending}
          />
          {creating && registration?.domain && <p>@{registration.domain}</p>}
          {creating && !problem && <p className="hint">{text.usernameHint}</p>}
        </div>
        {problem && <Problem>{problem}</Problem>}
        {(!open || registration?.enabled === false) && (
          <p className="text-muted-foreground">{text.closed}</p>
        )}
        <div className="actions">
          <Button type="submit" disabled={!name || pending} loading={loading}>
            {text.next}
          </Button>
          {open && (registration?.enabled || (!registration && !!error)) && (
            <Button
              type="button"
              variant="ghost"
              loading={switching}
              disabled={pending}
              onClick={switchMode}
            >
              {creating ? text.signIn : text.register}
            </Button>
          )}
        </div>
      </form>
    </>
  );
}

function Credential({ stage }: { stage: "password" | "register" | "totp" }) {
  const controller = useAuthController();
  const { busy, error, identifierDisplay } = useAuth();
  const loading = useDelayed(busy);
  const form = useErrorFocus(error);
  const [value, setValue] = useState("");
  const creating = stage === "register";
  const code = stage === "totp";
  const submit = creating
    ? controller.register
    : code
      ? controller.submitTotp
      : controller.submitPassword;
  const hint = creating ? text.passwordHint : code ? text.codeHint : undefined;
  return (
    <>
      <h1>{creating ? text.registerTitle : text.signInTitle}</h1>
      <form
        ref={form}
        method="post"
        aria-busy={busy}
        onSubmit={(event) => {
          event.preventDefault();
          if (busy || !value) return;
          setValue("");
          void submit(value);
        }}
      >
        <p>{identifierDisplay}</p>
        <div>
          <Input
            id={code ? "code" : "password"}
            type={code ? "text" : "password"}
            label={
              creating ? text.newPassword : code ? text.code : text.password
            }
            autoComplete={
              creating
                ? "new-password"
                : code
                  ? "one-time-code"
                  : "current-password"
            }
            autoFocus
            value={value}
            onChange={setValue}
            disabled={busy}
          />
          {hint && !error && <p className="hint">{hint}</p>}
        </div>
        {error != null && <Problem>{errorText(error, stage)}</Problem>}
        <div className="actions">
          <Button type="submit" loading={loading} disabled={!value || busy}>
            {creating ? text.register : code ? text.verify : text.signIn}
          </Button>
          <Button
            type="button"
            variant="ghost"
            disabled={busy}
            onClick={controller.restart}
          >
            {text.change}
          </Button>
        </div>
      </form>
    </>
  );
}

const uuid = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
export function validId(value: unknown): value is string {
  return typeof value === "string" && uuid.test(value);
}

// The browser client casts JSON to Session without validating the response.
function identityId(session: Session | null | undefined) {
  const id = session?.identity?.id;
  return validId(id) ? id : null;
}

type SignInProps = { onComplete: (identityId: string) => void };

function Steps({ onComplete, open }: SignInProps & { open: boolean }) {
  const controller = useAuthController();
  const { stage, result, error } = useAuth();
  const id = identityId(result?.session);
  useEffect(() => {
    if (id) onComplete(id);
  }, [id, onComplete]);

  if (stage === "identifier") return <Identify open={open} />;
  if (stage === "password" || stage === "register" || stage === "totp") {
    return <Credential stage={stage} key={stage} />;
  }
  if (error || (stage === "complete" && !id)) {
    return (
      <>
        <Problem>{error ? errorText(error) : text.sessionError}</Problem>
        <Button onClick={controller.restart}>{text.retry}</Button>
      </>
    );
  }
  return <Loading>{text.loading}</Loading>;
}

function SignIn({ onComplete }: SignInProps) {
  const [open, setOpen] = useState(false);
  const [controller] = useState(() => {
    const auth: AuthController = new AuthController({
      client,
      mode: "inline",
      createFlow: async () => {
        const flow = await client.initLoginFlow();
        setOpen(flow.registration_mode === "open");
        return flow;
      },
      capabilities: () => ({
        registration: auth.getSnapshot().registration?.enabled === true,
        passphrase: false,
      }),
    });
    return auth;
  });
  return (
    <AuthRoot controller={controller}>
      <Wordmark />
      <Steps open={open} onComplete={onComplete} />
    </AuthRoot>
  );
}

export function Auth() {
  const [session, setSession] = useState<
    Session | null | "checking" | "missing" | "failed" | "changed"
  >("checking");
  const [logout, setLogout] = useState<
    "idle" | "busy" | "failed" | "unconfirmed"
  >("idle");

  const signingOut = useDelayed(logout === "busy");
  // A retry must still confirm the identity from the completed flow.
  const expectedId = useRef<string | null>(null);
  const check = useCallback((signedInId?: string) => {
    if (signedInId) expectedId.current = signedInId;
    // whoamiWithAccount distinguishes a 401 from a malformed 200 with JSON null.
    void client.whoamiWithAccount().then(
      (response) => {
        const current = response?.session ?? null;
        const id = identityId(current);
        if (response !== null && !id) {
          setSession("failed");
        } else if (id && expectedId.current && id !== expectedId.current) {
          setSession("changed");
        } else {
          setSession(!current && signedInId ? "missing" : current);
        }
      },
      () => setSession("failed"),
    );
  }, []);

  useEffect(() => {
    void check();
  }, [check]);

  const endSession = useCallback((reason: "changed" | null) => {
    expectedId.current = null;
    setSession(reason);
  }, []);

  async function signOut() {
    setLogout("busy");
    try {
      await client.logout();
    } catch (error) {
      // A 401 can mean either an expired session or a rejected CSRF check.
      if (!(error instanceof PyratiteError && error.status === 401)) {
        setLogout("unconfirmed");
        return;
      }
    }
    const response = await client.whoamiWithAccount().catch(() => undefined);
    const id = identityId(response?.session);
    if (
      id &&
      session &&
      typeof session === "object" &&
      id !== session.identity.id
    ) {
      setSession("changed");
      setLogout("idle");
      return;
    }
    if (response !== null) {
      if (id && response && session !== "changed") setSession(response.session);
      setLogout(id ? "failed" : "unconfirmed");
      return;
    }
    setLogout("idle");
    endSession(null);
  }

  if (session === "checking")
    return (
      <main className="auth">
        <Loading>{text.checking}</Loading>
      </main>
    );
  if (session === "missing" || session === "failed") {
    return (
      <main className="auth">
        <Problem>
          {session === "missing" ? text.missingSession : text.sessionError}
        </Problem>
        <Button
          onClick={() => {
            setSession("checking");
            void check();
          }}
        >
          {text.retry}
        </Button>
      </main>
    );
  }
  if (!session)
    return (
      <main className="auth">
        <SignIn onComplete={check} />
      </main>
    );
  if (typeof session === "object" && logout === "idle") {
    return (
      <Suspense
        fallback={
          <main className="auth">
            <Loading>{text.loadingWorkspaces}</Loading>
          </main>
        }
      >
        <WorkspaceEntry
          key={session.identity.id}
          identityId={session.identity.id}
          onSessionEnd={endSession}
          onSignOut={signOut}
        />
      </Suspense>
    );
  }
  return (
    <main className="auth">
      {typeof session === "object" && logout === "failed" && (
        <h1>{session.identity.display_name || session.username}</h1>
      )}
      {logout === "failed" || logout === "unconfirmed" ? (
        <Problem>{text.signOutError}</Problem>
      ) : session === "changed" ? (
        <Problem>{text.changedSession}</Problem>
      ) : null}
      <Button
        disabled={logout === "busy"}
        loading={signingOut}
        onClick={signOut}
      >
        {text.signOut}
      </Button>
    </main>
  );
}
