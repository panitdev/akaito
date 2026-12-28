import { Button } from "@charlotte-ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
  DialogTrigger,
  DialogClose,
} from "@charlotte-ui/dialog";
import {
  Select,
  SelectTrigger,
  SelectContent,
  SelectItem,
  SelectValue,
} from "@charlotte-ui/select";
import { motion, useReducedMotion } from "framer-motion";
import { ChevronDown } from "lucide-react";
import { useState, useEffect, useLayoutEffect, useRef, useId } from "react";
import { Problem } from "../feedback";
import { language, text } from "../text";
import { useClient, useWorkspace } from "./data";
import { travel, still } from "./motion";
import type { Provider, Providers, Selection } from "./model";

const ko = language === "ko";
const t = (en: string, kr: string) => (ko ? kr : en);
const names = { openai: "OpenAI", anthropic: "Anthropic" };
const providers = Object.keys(names) as Provider[];
const modelLabel = t("Model", "모델");
const cancel = t("Cancel", "취소");
const keyLabel = t("API key", "API 키");

export function useProviders() {
  const client = useClient();
  const [state, set] = useState<Providers | null>();
  const [revision, reload] = useState(0);
  const [busy, setBusy] = useState(false);
  const [versions, change] = useState({ openai: 0, anthropic: 0 });
  useEffect(() => {
    const c = new AbortController();
    client.providers(c.signal).then(
      (d) => {
        if (!c.signal.aborted) set(d);
      },
      () => {
        if (!c.signal.aborted) set(null);
      },
    );
    return () => c.abort();
  }, [client, revision]);
  return {
    state,
    busy,
    setBusy,
    versions,
    retry: () => {
      reload((n) => n + 1);
    },
    saved: (provider: Provider, configured: boolean) => {
      set((old) => old && { ...old, [provider]: { configured } });
      if (configured)
        change((old) => ({ ...old, [provider]: old[provider] + 1 }));
    },
  };
}
type Keys = ReturnType<typeof useProviders>;

function KeyEditor({
  provider,
  keys,
  remove = false,
  onDone,
  autoFocus = false,
}: {
  provider: Provider;
  keys: Keys;
  remove?: boolean;
  onDone?: () => void;
  autoFocus?: boolean;
}) {
  const client = useClient();
  const input = useRef<HTMLInputElement>(null);
  const [error, setError] = useState(false);
  const request = useRef<AbortController | null>(null);
  const id = useId();
  // Keep the secret outside React, browser form submission and the action retry cache.
  useLayoutEffect(() => {
    const field = input.current;
    function clear() {
      if (field) field.value = "";
    }
    window.addEventListener("pagehide", clear);
    return () => {
      clear();
      window.removeEventListener("pagehide", clear);
      request.current?.abort();
    };
  }, []);
  async function save() {
    if (keys.busy) return;
    const field = input.current;
    if (!remove && !field?.value.trim()) {
      field?.focus();
      return;
    }
    const c = new AbortController();
    request.current = c;
    keys.setBusy(true);
    setError(false);
    try {
      await client.saveKey(
        provider,
        remove ? null : field!.value.trim(),
        c.signal,
      );
      if (c.signal.aborted) return;
      if (field) field.value = "";
      keys.saved(provider, !remove);
      onDone?.();
    } catch {
      if (!c.signal.aborted) setError(true);
    } finally {
      keys.setBusy(false);
    }
  }
  return (
    <div className="field">
      {!remove && (
        <label htmlFor={id}>
          {names[provider]} {keyLabel}
        </label>
      )}
      <div className="row">
        {!remove && (
          <input
            ref={input}
            id={id}
            className="plain-input grow"
            type="password"
            form={id + "-detached"}
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
            data-1p-ignore=""
            data-lpignore="true"
            placeholder={names[provider] + " " + keyLabel}
            autoFocus={autoFocus}
            disabled={keys.busy}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void save();
              }
            }}
          />
        )}
        <Button
          type="button"
          variant="outline"
          className={remove ? "remove-key" : ""}
          disabled={keys.busy}
          onClick={save}
        >
          {remove
            ? t("Confirm deletion", "삭제 확인")
            : t("Check and save", "확인 후 저장")}
        </Button>
      </div>
      {error && (
        <Problem>
          {remove
            ? t(
                "Couldn’t confirm deletion. Check the key status and try again.",
                "삭제를 확인하지 못했습니다. 키 상태를 확인하고 다시 시도하세요.",
              )
            : t(
                "Couldn’t verify the key. Check it and try again.",
                "키를 확인하지 못했습니다. 키를 확인하고 다시 시도하세요.",
              )}
        </Problem>
      )}
    </div>
  );
}

function KeyDialog({ keys, selected }: { keys: Keys; selected?: Provider }) {
  const { departments, partial, error, loading } = useWorkspace();
  const [open, setOpen] = useState(false);
  const [editing, edit] = useState<{
    provider: Provider;
    remove: boolean;
  } | null>(null);
  const close = useRef<HTMLButtonElement>(null);
  // Both dialog variants restore focus to their trigger. Redirect just
  // that focus event when a successful save has revealed the model.
  const focusModel = useRef(false);
  return (
    <Dialog
      open={open}
      dismissible={!keys.busy}
      onOpenChange={(next) => {
        if (!keys.busy) {
          setOpen(next);
          edit(null);
          if (next) focusModel.current = false;
        }
      }}
    >
      <DialogTrigger asChild>
        <Button
          variant="outline"
          type="button"
          disabled={keys.busy}
          onFocus={() => {
            if (focusModel.current) {
              focusModel.current = false;
              document.getElementById("model")?.focus();
            }
          }}
        >
          {t("Manage API keys", "API 키 관리")}
        </Button>
      </DialogTrigger>
      <DialogContent
        showCloseButton={false}
        drawerContentClassName="key-shell"
        className="product key-dialog"
      >
        <DialogTitle>{t("API keys", "API 키")}</DialogTitle>
        <DialogDescription className="mut sm">
          {t(
            "All departments in this workspace share these keys. Deleting a key stops coordinators using it from answering.",
            "이 워크스페이스의 모든 부서가 함께 씁니다. 키를 지우면 그 업체를 쓰는 코디네이터가 답할 수 없습니다.",
          )}
        </DialogDescription>
        <div className="choices">
          {providers.map((provider) => {
            const configured = keys.state![provider].configured;
            const used = departments
              .filter((d) => d.coordinator_config?.provider === provider)
              .map((d) => d.name)
              .join(", ");
            const current = editing?.provider === provider;
            const action = configured ? t("Replace", "교체") : t("Add", "추가");
            const del = t("Delete", "삭제");
            return (
              <section
                key={provider}
                className="key-row"
                aria-label={names[provider]}
              >
                <div className="row">
                  <div className="grow">
                    <b>{names[provider]}</b>
                    <p className="mut sm">
                      {configured
                        ? t("Saved", "저장됨")
                        : t("No key", "키 없음")}
                      {used &&
                        " · " +
                          (ko ? used + "에서 사용 중" : "Used by " + used)}
                    </p>
                  </div>
                  {current ? (
                    <Button
                      type="button"
                      variant="outline"
                      autoFocus
                      disabled={keys.busy}
                      onClick={() => {
                        edit(null);
                        close.current?.focus();
                      }}
                    >
                      {cancel}
                    </Button>
                  ) : (
                    <>
                      {keys.state!.available && (
                        <Button
                          type="button"
                          variant="outline"
                          aria-label={action + " · " + names[provider]}
                          disabled={keys.busy}
                          onClick={() => edit({ provider, remove: false })}
                        >
                          {action}
                        </Button>
                      )}
                      {configured && (
                        <Button
                          type="button"
                          variant="outline"
                          className="remove-key"
                          aria-label={del + " · " + names[provider]}
                          disabled={keys.busy}
                          onClick={() => edit({ provider, remove: true })}
                        >
                          {del}
                        </Button>
                      )}
                    </>
                  )}
                </div>
                {open && current && (
                  <>
                    {editing.remove && (
                      <p role="alert">
                        {ko
                          ? names[provider] + " 키를 삭제할까요?"
                          : "Delete the " + names[provider] + " key?"}{" "}
                        {used &&
                          (ko
                            ? used + "에서 답변할 수 없게 됩니다."
                            : used + " will no longer be able to answer.")}
                      </p>
                    )}
                    {editing.remove &&
                    (partial.departments || error || loading) ? (
                      <Problem>
                        {t(
                          "Couldn’t check all departments. Reload before deleting.",
                          "모든 부서를 확인할 수 없습니다. 삭제하기 전에 다시 불러오세요.",
                        )}
                      </Problem>
                    ) : (
                      <KeyEditor
                        keys={keys}
                        provider={provider}
                        remove={editing.remove}
                        autoFocus
                        onDone={() => {
                          edit(null);
                          if (selected === provider && !editing.remove) {
                            focusModel.current = true;
                            setOpen(false);
                          } else close.current?.focus();
                        }}
                      />
                    )}
                  </>
                )}
              </section>
            );
          })}
        </div>
        <DialogClose asChild>
          <Button
            ref={close}
            type="button"
            className="justify-self-end"
            disabled={keys.busy}
          >
            {t("Close", "닫기")}
          </Button>
        </DialogClose>
      </DialogContent>
    </Dialog>
  );
}

const nonChat =
  /(?:^|[-_.])(embeddings?|whisper|tts|speech|audio|transcrib\w*|transcription|images?|dall-e|moderation|realtime|sora)(?:[-_.]|$)/i;
function Model({
  provider,
  value,
  saved,
  onChange,
  focus,
  invalid,
  disabled,
}: {
  disabled: boolean;
  provider: Provider;
  value: string;
  saved?: string;
  onChange: (model: string) => void;
  focus: boolean;
  invalid: boolean;
}) {
  const client = useClient();
  const [models, set] = useState<string[] | null>();
  const [open, show] = useState(false);
  const [active, highlight] = useState(-1);
  const [filter, search] = useState(false);
  useEffect(() => {
    const c = new AbortController();
    client.models(provider, c.signal).then(
      ({ models }) => {
        if (!c.signal.aborted)
          set([
            ...new Set(
              models.filter((m) => provider !== "openai" || !nonChat.test(m)),
            ),
          ]);
      },
      () => {
        if (!c.signal.aborted) set(null);
      },
    );
    return () => c.abort();
  }, [client, provider]);
  const options =
    models?.filter(
      (m) => !filter || m.toLowerCase().includes(value.toLowerCase()),
    ) ?? [];
  const visible = open && !!options.length;
  useLayoutEffect(() => {
    if (visible && active >= 0)
      document
        .getElementById("option-" + active)
        ?.scrollIntoView({ block: "nearest" });
  }, [visible, active]);
  function choose(model: string) {
    onChange(model);
    show(false);
    highlight(-1);
    search(false);
  }
  return (
    <div className="field">
      <label htmlFor="model">{modelLabel}</label>
      <div className="model-picker">
        <input
          id="model"
          disabled={disabled}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={visible}
          aria-controls="model-options"
          aria-describedby="model-info"
          aria-invalid={invalid}
          aria-activedescendant={
            visible && active >= 0 ? "option-" + active : undefined
          }
          autoComplete="off"
          autoFocus={focus}
          className="plain-input"
          placeholder={t(
            "Search or enter a model ID",
            "모델 검색 또는 ID 입력",
          )}
          value={value}
          onChange={(e) => {
            onChange(e.target.value);
            search(true);
            show(true);
            highlight(-1);
          }}
          onClick={() => show(true)}
          onFocus={(e) => e.target.select()}
          onBlur={() => {
            show(false);
            search(false);
            highlight(-1);
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return;
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              show(true);
              if (options.length)
                highlight(
                  e.key === "ArrowDown"
                    ? (active + 1) % options.length
                    : active <= 0
                      ? options.length - 1
                      : active - 1,
                );
            }
            if (e.key === "Escape" || (e.key === "Enter" && open)) {
              e.preventDefault();
              choose(
                e.key === "Enter" && options[active] ? options[active] : value,
              );
            }
          }}
        />
        <ChevronDown aria-hidden size={15} />
        <ul
          id="model-options"
          role="listbox"
          aria-label={modelLabel}
          hidden={!visible}
        >
          {visible &&
            options.map((m, i) => (
              <li
                role="option"
                key={m}
                id={"option-" + i}
                aria-selected={i === active}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => choose(m)}
              >
                {m}
              </li>
            ))}
        </ul>
      </div>
      <span className="mut sm" role="status" id="model-info">
        {models === null
          ? t(
              "Couldn’t load models. Enter an ID.",
              "모델을 불러오지 못했습니다. ID를 입력하세요.",
            ) + " "
          : null}
        {saved &&
          models !== undefined &&
          !models?.includes(saved) &&
          (ko
            ? "저장된 모델: " + saved + (models ? " (목록에 없음)" : "")
            : "Saved model: " + saved + (models ? " (not listed)" : ""))}
        {invalid &&
          t(
            "Enter a model ID of up to 240 characters.",
            "모델 ID를 240자 이내로 입력하세요.",
          )}
      </span>
    </div>
  );
}

export function Coordinator({
  keys,
  machine,
  server,
  selection,
  saved,
  choose,
  invalid,
  disabled,
}: {
  keys: Keys;
  machine: string;
  server: boolean;
  selection: Selection;
  saved?: Selection | null;
  choose: (server: boolean, selection: Selection) => void;
  invalid: boolean;
  disabled: boolean;
}) {
  const { provider, model } = selection;
  const reduce = useReducedMotion();
  const content = useRef<HTMLDivElement>(null);
  const [height, measure] = useState<number>();
  const [closing, setClosing] = useState(false);
  const available = keys.state?.available;
  const existing = !!saved || server;
  const configured = keys.state?.[provider].configured;
  const [focus, moveFocus] = useState(false);
  useLayoutEffect(() => {
    const node = content.current;
    if (!node) return;
    const update = () => measure(node.offsetHeight);
    update();
    const observer = new ResizeObserver(update);
    observer.observe(node);
    return () => observer.disconnect();
  }, [server, available, configured, existing]);
  if (!available && !existing)
    return keys.state === null ? (
      <Button type="button" variant="outline" onClick={keys.retry}>
        {t(
          "Retry loading coordinator options",
          "코디네이터 옵션 다시 불러오기",
        )}
      </Button>
    ) : null;
  return (
    <>
      <div
        className="choices"
        role="radiogroup"
        aria-label={t("Run coordinator on", "코디네이터 실행 위치")}
      >
        {[false, true].map((remote) => (
          <label key={String(remote)} className="place">
            <input
              type="radio"
              name="place"
              checked={remote === server}
              disabled={disabled || keys.busy || (remote && !available)}
              onChange={() => {
                setClosing(!remote && !reduce);
                moveFocus(false);
                choose(remote, selection);
              }}
            />
            <span>
              {remote
                ? t("Run on server", "서버에서 실행")
                : ko
                  ? machine + "에서 실행"
                  : "Run on " + machine}
            </span>
            <span className="sm mut">
              {remote
                ? t(
                    "Answers while the machine is offline. Can’t read code. Your API key is billed.",
                    "머신이 꺼져 있어도 답합니다. 코드는 읽지 못하고, 내 API 키로 요금이 나갑니다.",
                  )
                : t(
                    "Can read repository code. The machine must be online to answer.",
                    "저장소 코드를 읽을 수 있습니다. 머신이 켜져 있어야 답합니다.",
                  )}
            </span>
          </label>
        ))}
      </div>
      <motion.div
        className="server-fields"
        initial={false}
        inert={!server}
        animate={{ height: server ? (height ?? "auto") : 0 }}
        transition={reduce ? still : travel}
        onAnimationComplete={() => {
          if (!server) setClosing(false);
        }}
      >
        <div ref={content} className="server-inner">
          {(server || closing) &&
            (available ? (
              <>
                <div className="settings-pair">
                  <div className="field">
                    <label htmlFor="provider">
                      {t("Provider", "제공업체")}
                    </label>
                    <Select
                      value={provider}
                      disabled={disabled || keys.busy}
                      onValueChange={(p) => {
                        if (p === "openai" || p === "anthropic") {
                          moveFocus(false);
                          choose(true, {
                            provider: p,
                            model: p === saved?.provider ? saved.model : "",
                          });
                        }
                      }}
                    >
                      <SelectTrigger id="provider">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent className="product">
                        {providers.map((p) => (
                          <SelectItem key={p} value={p}>
                            {names[p]}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </div>
                  {configured ? (
                    <Model
                      disabled={disabled}
                      key={provider + keys.versions[provider]}
                      provider={provider}
                      value={model}
                      saved={
                        provider === saved?.provider ? saved.model : undefined
                      }
                      onChange={(model) => choose(true, { provider, model })}
                      focus={focus}
                      invalid={invalid}
                    />
                  ) : (
                    <KeyEditor
                      key={provider + String(server)}
                      provider={provider}
                      keys={keys}
                      onDone={() => moveFocus(true)}
                    />
                  )}
                </div>
                <p className="mut sm">
                  {configured
                    ? ko
                      ? "채팅과 이슈 내용이 " +
                        names[provider] +
                        (provider === "openai" ? "로" : "으로") +
                        " 전송됩니다."
                      : "Chat and issue content is sent to " +
                        names[provider] +
                        "."
                    : t(
                        "Saved keys are never shown again. Save the key to choose a model.",
                        "저장한 키는 다시 표시되지 않습니다. 키를 저장하면 모델을 고를 수 있습니다.",
                      )}
                </p>
                {!configured && model && (
                  <p className="mut sm">
                    {t("Model: ", "모델: ")}
                    {model}
                  </p>
                )}
              </>
            ) : (
              <div role="status">
                {names[provider]} · {model}{" "}
                {keys.state === null ? (
                  <Button type="button" variant="outline" onClick={keys.retry}>
                    {text.retry}
                  </Button>
                ) : (
                  keys.state &&
                  t(
                    "Server coordinators are disabled on this instance and can’t answer. Switch to the machine to resume chat.",
                    "이 인스턴스에서 서버 코디네이터가 비활성화되어 답변할 수 없습니다. 머신으로 전환하세요.",
                  )
                )}
              </div>
            ))}
        </div>
      </motion.div>
      {keys.state && (
        <div>
          <KeyDialog keys={keys} selected={server ? provider : undefined} />
        </div>
      )}
    </>
  );
}
