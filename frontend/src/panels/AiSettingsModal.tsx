import { useEffect, useId, useMemo, useRef, useState } from "react";
import type {
  AiSettings,
  ProviderKind,
  ProviderProfile,
  VaultStatusMode,
  WebSearchProviderKind,
} from "../api/types";

const DEFAULT_TAVILY_KEY_ID = "web_search_tavily_key";
const DEFAULT_BRAVE_KEY_ID = "web_search_brave_key";

interface ProviderPreset {
  kind: ProviderKind;
  label: string;
  defaultDisplayName: string;
  defaultEndpoint: string;
  defaultCliCommand: string;
  defaultKeyId: string;
  requiresKey: boolean;
  recommendedModels: string[];
}

const PROVIDER_PRESETS: Record<ProviderKind, ProviderPreset> = {
  gemini: {
    kind: "gemini",
    label: "Google Gemini (Google AI Studio)",
    defaultDisplayName: "Google Gemini",
    defaultEndpoint: "https://generativelanguage.googleapis.com",
    defaultCliCommand: "",
    defaultKeyId: "gemini_key",
    requiresKey: true,
    recommendedModels: [
      "gemini-2.5-pro",
      "gemini-2.5-flash",
      "gemini-4-hydrogen",
    ],
  },
  open_ai: {
    kind: "open_ai",
    label: "OpenAI",
    defaultDisplayName: "OpenAI",
    defaultEndpoint: "https://api.openai.com/v1",
    defaultCliCommand: "",
    defaultKeyId: "openai_key",
    requiresKey: true,
    recommendedModels: ["gpt-5", "gpt-4.1", "o4-mini", "gpt-4o-mini"],
  },
  anthropic: {
    kind: "anthropic",
    label: "Anthropic (Claude)",
    defaultDisplayName: "Anthropic",
    defaultEndpoint: "https://api.anthropic.com/v1",
    defaultCliCommand: "",
    defaultKeyId: "anthropic_key",
    requiresKey: true,
    recommendedModels: [
      "claude-sonnet-4-5",
      "claude-opus-4-5",
      "claude-haiku-4-5",
    ],
  },
  open_router: {
    kind: "open_router",
    label: "OpenRouter",
    defaultDisplayName: "OpenRouter",
    defaultEndpoint: "https://openrouter.ai/api/v1",
    defaultCliCommand: "",
    defaultKeyId: "openrouter_key",
    requiresKey: true,
    recommendedModels: [
      "openai/gpt-5",
      "anthropic/claude-sonnet-4.5",
      "google/gemini-2.5-pro",
    ],
  },
  antigravity: {
    kind: "antigravity",
    label: "Antigravity (公式 agy CLI)",
    defaultDisplayName: "Antigravity (agy CLI)",
    defaultEndpoint: "",
    defaultCliCommand: "agy",
    defaultKeyId: "antigravity_key",
    requiresKey: false,
    recommendedModels: [
      "gemini-4-hydrogen-medium",
      "gemini-4-hydrogen-high",
      "gemini-4-neon-medium",
      "claude-sonnet-5-5-medium",
    ],
  },
  open_code: {
    kind: "open_code",
    label: "OpenCode (CLI / ローカルサーバー)",
    defaultDisplayName: "OpenCode",
    defaultEndpoint: "",
    defaultCliCommand: "opencode",
    defaultKeyId: "opencode_key",
    requiresKey: false,
    recommendedModels: ["gpt-5", "claude-sonnet-4-5", "gemini-2.5-pro"],
  },
  local_llm: {
    kind: "local_llm",
    label: "ローカルLLM (Ollama / LM Studio)",
    defaultDisplayName: "Local LLM",
    defaultEndpoint: "http://localhost:11434/v1",
    defaultCliCommand: "",
    defaultKeyId: "local_llm_key",
    requiresKey: false,
    recommendedModels: ["qwen2.5-coder:14b", "llama3.3:70b", "gemma3:12b"],
  },
  cli: {
    kind: "cli",
    label: "ローカルCLI",
    defaultDisplayName: "Local CLI",
    defaultEndpoint: "",
    defaultCliCommand: "claude",
    defaultKeyId: "cli_key",
    requiresKey: false,
    recommendedModels: ["claude-sonnet-4-5", "gpt-5", "gemini-2.5-pro"],
  },
};

function slugifyModelName(raw: string): string {
  const s = raw
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return s || "model";
}

function generateUniqueProfileId(
  kind: ProviderKind,
  modelName: string,
  existingProfiles: ProviderProfile[],
): string {
  const base = `${kind.replace(/_/g, "-")}:${slugifyModelName(modelName)}`;
  const ids = new Set(existingProfiles.map((p) => p.id));
  if (!ids.has(base)) return base;
  let seq = 2;
  while (ids.has(`${base}-${seq}`)) {
    seq += 1;
  }
  return `${base}-${seq}`;
}

function vaultStatusLabel(status: VaultStatusMode): string {
  switch (status) {
    case "os_master_key":
      return "OS保護マスター鍵（ai-secrets.vault暗号化）";
    case "passphrase_unlocked":
      return "アプリ専用パスフレーズ（解除済み）";
    case "passphrase_locked":
      return "ロック中（パスフレーズ入力が必要）";
    case "unavailable":
      return "OS暗号鍵ストア利用不可";
  }
}

type ModalTab = "providers" | "review";

interface AiSettingsModalProps {
  open: boolean;
  aiSettings: AiSettings;
  configuredSecretKeys: string[];
  vaultStatus?: VaultStatusMode;
  onClose: () => void;
  onUpdateSettings: (settings: AiSettings) => Promise<void>;
  onStoreApiKey: (keyId: string, apiKey: string) => Promise<void>;
  onDeleteApiKey: (keyId: string) => Promise<void>;
  onFetchProviderModels?: (
    kind: ProviderKind,
    endpointUrl: string | null,
    profileId: string | null,
    apiKey: string | null,
  ) => Promise<string[]>;
  onSetVaultPassphrase?: (passphrase: string | null) => Promise<void>;
  onUnlockSecretVault?: (passphrase: string) => Promise<void>;
}

export function AiSettingsModal({
  open,
  aiSettings,
  configuredSecretKeys,
  vaultStatus = "os_master_key",
  onClose,
  onUpdateSettings,
  onStoreApiKey,
  onDeleteApiKey,
  onFetchProviderModels,
  onSetVaultPassphrase,
  onUnlockSecretVault,
}: AiSettingsModalProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);
  const modelDatalistId = useId();
  const kindSelectId = useId();
  const apiKeyInputId = useId();
  const modelSelectId = useId();
  const modelFilterId = useId();
  const customModelInputId = useId();
  const displayNameInputId = useId();
  const passphraseInputId = useId();

  const activeProfile =
    aiSettings.profiles.find((p) => p.id === aiSettings.active_profile_id) ??
    aiSettings.profiles[0] ??
    null;

  const initialKind: ProviderKind = activeProfile?.kind ?? "open_ai";
  const initialPreset = PROVIDER_PRESETS[initialKind];

  const [activeTab, setActiveTab] = useState<ModalTab>("providers");
  const [kind, setKind] = useState<ProviderKind>(initialKind);
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [modelName, setModelName] = useState(
    activeProfile?.model_name ?? initialPreset.recommendedModels[0],
  );
  const [modelSearch, setModelSearch] = useState("");
  const [fetchedModelsByKind, setFetchedModelsByKind] = useState<
    Partial<Record<ProviderKind, string[]>>
  >({});
  const [fetchingModels, setFetchingModels] = useState(false);
  const [endpointUrl, setEndpointUrl] = useState(
    activeProfile?.endpoint_url ?? initialPreset.defaultEndpoint,
  );
  const [cliCommand, setCliCommand] = useState(
    activeProfile?.cli_command ?? initialPreset.defaultCliCommand,
  );
  const [maxRetries, setMaxRetries] = useState(aiSettings.max_retries);
  const [reviewerEnabled, setReviewerEnabled] = useState(
    Boolean(aiSettings.reviewer_enabled),
  );
  const [reviewerProfileId, setReviewerProfileId] = useState(
    aiSettings.reviewer_profile_id ?? "",
  );
  const [reviewerMaxRounds, setReviewerMaxRounds] = useState(
    aiSettings.reviewer_max_rounds ?? 1,
  );
  const [webSearchEnabled, setWebSearchEnabled] = useState(
    Boolean(aiSettings.web_search?.enabled),
  );
  const [enableNativeSearch, setEnableNativeSearch] = useState(
    Boolean(aiSettings.web_search?.enable_provider_native_search),
  );
  const [webSearchProvider, setWebSearchProvider] =
    useState<WebSearchProviderKind>(
      aiSettings.web_search?.search_provider ?? "none",
    );
  const [webSearchMaxCalls, setWebSearchMaxCalls] = useState(
    aiSettings.web_search?.max_calls_per_turn ?? 3,
  );
  const [tavilyKeyInput, setTavilyKeyInput] = useState("");
  const [braveKeyInput, setBraveKeyInput] = useState("");
  const [timeoutSecs, setTimeoutSecs] = useState(
    activeProfile?.timeout_secs ?? 180,
  );
  const [passphraseInput, setPassphraseInput] = useState("");
  const [feedback, setFeedback] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [editingProfileId, setEditingProfileId] = useState<string | null>(null);
  const [editingDisplayName, setEditingDisplayName] = useState("");
  const [pendingDeleteKeyId, setPendingDeleteKeyId] = useState<string | null>(
    null,
  );

  const savedWebSearchEnabled = Boolean(aiSettings.web_search?.enabled);
  const savedEnableNativeSearch = Boolean(
    aiSettings.web_search?.enable_provider_native_search,
  );
  const savedWebSearchProvider: WebSearchProviderKind =
    aiSettings.web_search?.search_provider ?? "none";
  const savedWebSearchMaxCalls = aiSettings.web_search?.max_calls_per_turn ?? 3;

  useEffect(() => {
    setMaxRetries(aiSettings.max_retries);
    setReviewerEnabled(Boolean(aiSettings.reviewer_enabled));
    setReviewerProfileId(aiSettings.reviewer_profile_id ?? "");
    setReviewerMaxRounds(aiSettings.reviewer_max_rounds ?? 1);
    setWebSearchEnabled(savedWebSearchEnabled);
    setEnableNativeSearch(savedEnableNativeSearch);
    setWebSearchProvider(savedWebSearchProvider);
    setWebSearchMaxCalls(savedWebSearchMaxCalls);
  }, [
    aiSettings.max_retries,
    aiSettings.reviewer_enabled,
    aiSettings.reviewer_profile_id,
    aiSettings.reviewer_max_rounds,
    savedWebSearchEnabled,
    savedEnableNativeSearch,
    savedWebSearchProvider,
    savedWebSearchMaxCalls,
  ]);

  useEffect(() => {
    const dlg = dialogRef.current;
    if (!dlg) return;
    if (open) {
      if (!dlg.open) {
        if (typeof dlg.showModal === "function") {
          dlg.showModal();
        } else {
          dlg.setAttribute("open", "");
        }
      }
    } else {
      setApiKeyInput("");
      setPassphraseInput("");
      setPendingDeleteKeyId(null);
      setEditingProfileId(null);
      if (dlg.open) {
        if (typeof dlg.close === "function") {
          dlg.close();
        } else {
          dlg.removeAttribute("open");
        }
      }
    }
  }, [open]);

  const preset = PROVIDER_PRESETS[kind];
  const mergedModels = useMemo(() => {
    const combined = [
      ...(fetchedModelsByKind[kind] ?? []),
      ...preset.recommendedModels,
    ];
    const unique: string[] = [];
    for (const m of combined) {
      if (m && !unique.includes(m)) {
        unique.push(m);
      }
    }
    if (modelName.trim() && !unique.includes(modelName.trim())) {
      unique.unshift(modelName.trim());
    }
    const q = modelSearch.trim().toLowerCase();
    return q ? unique.filter((m) => m.toLowerCase().includes(q)) : unique;
  }, [
    fetchedModelsByKind,
    kind,
    modelName,
    modelSearch,
    preset.recommendedModels,
  ]);

  const effectiveKeyId = preset.defaultKeyId;
  const hasStoredKey = configuredSecretKeys.includes(effectiveKeyId);

  const keyDependents = useMemo(() => {
    if (!pendingDeleteKeyId) return [];
    return aiSettings.profiles.filter(
      (p) => p.secret_ref?.key_id === pendingDeleteKeyId,
    );
  }, [aiSettings.profiles, pendingDeleteKeyId]);

  const applyPresetDefaults = (nextKind: ProviderKind) => {
    const nextPreset = PROVIDER_PRESETS[nextKind];
    setKind(nextKind);
    setModelSearch("");
    setDisplayName("");
    setModelName(nextPreset.recommendedModels[0] ?? "");
    setEndpointUrl(nextPreset.defaultEndpoint);
    setCliCommand(nextPreset.defaultCliCommand);
    setTimeoutSecs(180);
  };

  const handleSaveKeyOnly = async () => {
    const rawValue = apiKeyInput;
    setApiKeyInput("");
    if (!rawValue) return;
    try {
      await onStoreApiKey(effectiveKeyId, rawValue);
      setFeedback(
        `APIキーを暗号化ストア (${effectiveKeyId}) へ保存しました。`,
      );
    } catch (err) {
      setFeedback(`登録エラー: ${String(err)}`);
    }
  };

  const handleFetchModels = async () => {
    if (!onFetchProviderModels || fetchingModels) return;
    setFetchingModels(true);
    setFeedback(null);
    try {
      const existingOfKind = aiSettings.profiles.find((p) => p.kind === kind);
      const models = await onFetchProviderModels(
        kind,
        endpointUrl.trim() || null,
        existingOfKind?.id ?? null,
        apiKeyInput.trim() || null,
      );
      setFetchedModelsByKind((prev) => ({ ...prev, [kind]: models }));
      if (models.length > 0 && !models.includes(modelName)) {
        setModelName(models[0]);
      }
      setFeedback(
        models.length > 0
          ? `${models.length} 件のモデルを取得しました。`
          : "モデル一覧が空でした。モデル名を直接入力してください。",
      );
    } catch (err) {
      setFeedback(`モデル一覧の取得に失敗: ${String(err)}`);
    } finally {
      setFetchingModels(false);
    }
  };

  const handleToggleAutoReview = (checked: boolean) => {
    setReviewerEnabled(checked);
    if (checked && !reviewerProfileId.trim() && aiSettings.profiles.length > 0) {
      const nonActive = aiSettings.profiles.find(
        (p) => p.id !== aiSettings.active_profile_id,
      );
      setReviewerProfileId(nonActive?.id ?? aiSettings.profiles[0].id);
    }
  };

  const handleRequestDeleteKey = async (keyId: string) => {
    const deps = aiSettings.profiles.filter(
      (p) => p.secret_ref?.key_id === keyId,
    );
    if (deps.length > 0) {
      setPendingDeleteKeyId(keyId);
      return;
    }
    try {
      await onDeleteApiKey(keyId);
      if (
        keyId === DEFAULT_TAVILY_KEY_ID &&
        aiSettings.web_search?.tavily_secret_ref?.key_id === keyId
      ) {
        await onUpdateSettings({
          ...aiSettings,
          web_search: {
            ...aiSettings.web_search,
            tavily_secret_ref: null,
          },
        });
      }
      if (
        keyId === DEFAULT_BRAVE_KEY_ID &&
        aiSettings.web_search?.brave_secret_ref?.key_id === keyId
      ) {
        await onUpdateSettings({
          ...aiSettings,
          web_search: {
            ...aiSettings.web_search,
            brave_secret_ref: null,
          },
        });
      }
      setFeedback(`キーID '${keyId}' を削除しました。`);
    } catch (err) {
      setFeedback(`削除エラー: ${String(err)}`);
    }
  };

  const handleConfirmDeleteKey = async () => {
    if (!pendingDeleteKeyId) return;
    const targetKey = pendingDeleteKeyId;
    setPendingDeleteKeyId(null);
    try {
      await onDeleteApiKey(targetKey);
      setFeedback(`キーID '${targetKey}' を削除しました。`);
    } catch (err) {
      setFeedback(`削除エラー: ${String(err)}`);
    }
  };

  if (!open) {
    return <dialog ref={dialogRef} className="modal-dialog" />;
  }

  return (
    <dialog
      ref={dialogRef}
      className="modal-dialog"
      aria-labelledby="ai-settings-title"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
    >
      <div className="modal-header">
        <h1 id="ai-settings-title">AI プロバイダ・BYOK 設定</h1>
        <button type="button" onClick={onClose}>
          閉じる
        </button>
      </div>

      <div className="modal-tabs" role="tablist" aria-label="AI設定タブ">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "providers"}
          className={`tab-btn ${activeTab === "providers" ? "active" : ""}`}
          onClick={() => setActiveTab("providers")}
        >
          プロバイダ・モデル登録
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "review"}
          className={`tab-btn ${activeTab === "review" ? "active" : ""}`}
          onClick={() => setActiveTab("review")}
        >
          自動レビュー・詳細
        </button>
      </div>

      <div className="modal-body">
        <div className="vault-status-pill" aria-live="polite">
          <span>暗号化ストア: {vaultStatusLabel(vaultStatus)}</span>
        </div>

        {feedback && (
          <div className="info-banner" role="status" aria-live="polite">
            {feedback}
          </div>
        )}

        {pendingDeleteKeyId && (
          <div className="warning-dialog-box" role="alertdialog" aria-live="assertive">
            <p>
              <strong>APIキー削除の確認:</strong> このキー（
              <code>{pendingDeleteKeyId}</code>
              ）を削除すると以下のモデルが利用できなくなります:
            </p>
            <ul>
              {keyDependents.map((p) => (
                <li key={p.id}>
                  {p.display_name} ({p.model_name})
                </li>
              ))}
            </ul>
            <div className="modal-inline-actions">
              <button
                type="button"
                className="btn-secondary"
                onClick={() => setPendingDeleteKeyId(null)}
              >
                キャンセル
              </button>
              <button
                type="button"
                className="btn-danger"
                onClick={() => void handleConfirmDeleteKey()}
              >
                削除を実行
              </button>
            </div>
          </div>
        )}

        {activeTab === "providers" && (
          <>
            {vaultStatus === "passphrase_locked" && onUnlockSecretVault && (
              <section className="modal-section vault-unlock-box">
                <h2>暗号化ストアのロック解除</h2>
                <form
                  className="modal-inline-row"
                  onSubmit={async (e) => {
                    e.preventDefault();
                    const pass = passphraseInput;
                    setPassphraseInput("");
                    if (!pass) return;
                    try {
                      await onUnlockSecretVault(pass);
                      setFeedback("暗号化ストアのロックを解除しました。");
                    } catch (err) {
                      setFeedback(`ロック解除エラー: ${String(err)}`);
                    }
                  }}
                >
                  <label htmlFor={passphraseInputId} className="visually-hidden">
                    Vault パスフレーズ
                  </label>
                  <input
                    id={passphraseInputId}
                    type="password"
                    value={passphraseInput}
                    onChange={(e) => setPassphraseInput(e.target.value)}
                    placeholder="アプリ専用パスフレーズを入力"
                    autoComplete="current-password"
                  />
                  <button type="submit">Vaultを解除</button>
                </form>
              </section>
            )}

            <section className="modal-section">
              <h2>プロバイダ認証 &amp; モデル追加</h2>
              <p className="muted-text">
                1 つの API キーを共有して、同じプロバイダの複数モデル（例:
                helium / hydrogen / neon）を個別登録できます。
              </p>
              <form
                className="modal-form"
                onSubmit={async (e) => {
                  e.preventDefault();
                  if (saving) return;
                  const trimmedModel = modelName.trim();
                  if (!trimmedModel) return;
                  const rawKey = apiKeyInput;
                  setApiKeyInput("");
                  const resolvedKeyId = effectiveKeyId;
                  const needsSecret =
                    preset.requiresKey ||
                    Boolean(rawKey) ||
                    configuredSecretKeys.includes(resolvedKeyId);

                  const newProfileId = generateUniqueProfileId(
                    kind,
                    trimmedModel,
                    aiSettings.profiles,
                  );

                  setSaving(true);
                  try {
                    if (rawKey) {
                      await onStoreApiKey(resolvedKeyId, rawKey);
                    }
                    const newProfile: ProviderProfile = {
                      id: newProfileId,
                      kind,
                      display_name:
                        displayName.trim() ||
                        `${preset.defaultDisplayName} / ${trimmedModel}`,
                      model_name: trimmedModel,
                      endpoint_url:
                        kind === "cli" || kind === "antigravity"
                          ? null
                          : endpointUrl.trim()
                            ? endpointUrl.trim()
                            : null,
                      cli_command:
                        kind === "cli" || kind === "antigravity"
                          ? cliCommand.trim() || preset.defaultCliCommand || null
                          : kind === "open_code" && !endpointUrl.trim()
                            ? cliCommand.trim() ||
                              preset.defaultCliCommand ||
                              null
                            : null,
                      cli_args: [],
                      secret_ref:
                        kind === "cli" ||
                        kind === "antigravity" ||
                        !needsSecret
                          ? null
                          : { key_id: resolvedKeyId },
                      timeout_secs: Math.min(
                        600,
                        Math.max(10, Math.round(timeoutSecs)),
                      ),
                    };
                    const nextRegisteredKeys =
                      newProfile.secret_ref &&
                      !aiSettings.registered_secret_keys.includes(
                        newProfile.secret_ref.key_id,
                      )
                        ? [
                            ...aiSettings.registered_secret_keys,
                            newProfile.secret_ref.key_id,
                          ]
                        : aiSettings.registered_secret_keys;
                    const nextActiveId =
                      aiSettings.active_profile_id ?? newProfile.id;
                    await onUpdateSettings({
                      ...aiSettings,
                      active_profile_id: nextActiveId,
                      profiles: [...aiSettings.profiles, newProfile],
                      registered_secret_keys: nextRegisteredKeys,
                      max_retries: Math.min(
                        2,
                        Math.max(0, Math.round(maxRetries)),
                      ),
                    });
                    setDisplayName("");
                    setFeedback(
                      `モデル '${newProfile.display_name}' (${newProfile.model_name}) を登録しました。`,
                    );
                  } catch (err) {
                    setFeedback(`設定保存エラー: ${String(err)}`);
                  } finally {
                    setSaving(false);
                  }
                }}
              >
                <div className="form-field">
                  <label htmlFor={kindSelectId}>1. プロバイダ種別</label>
                  <select
                    id={kindSelectId}
                    aria-label="プロバイダ種別"
                    value={kind}
                    onChange={(e) =>
                      applyPresetDefaults(e.target.value as ProviderKind)
                    }
                  >
                    {(Object.keys(PROVIDER_PRESETS) as ProviderKind[]).map(
                      (k) => (
                        <option key={k} value={k}>
                          {PROVIDER_PRESETS[k].label}
                        </option>
                      ),
                    )}
                  </select>
                </div>

                {kind === "antigravity" && (
                  <div className="info-banner">
                    公式 <code>agy</code> CLI（事前に <code>agy</code>{" "}
                    でサインイン済みのアカウント）を呼び出します。APIキーは不要です。
                  </div>
                )}

                {kind !== "cli" && kind !== "antigravity" && (
                  <div className="form-field">
                    <label htmlFor={apiKeyInputId}>
                      2. APIキー（プロバイダ共有）{" "}
                      {hasStoredKey ? (
                        <span className="key-saved-badge">保存済み</span>
                      ) : !preset.requiresKey ? (
                        <span className="muted-text">
                          （ローカル実行時は省略可）
                        </span>
                      ) : null}
                    </label>
                    <div className="modal-inline-row">
                      <input
                        id={apiKeyInputId}
                        type="password"
                        aria-label="APIキー値"
                        value={apiKeyInput}
                        onChange={(e) => setApiKeyInput(e.target.value)}
                        placeholder={
                          hasStoredKey
                            ? "変更する場合のみ新しい API キーを入力"
                            : "ai-secrets.vault に暗号化保存"
                        }
                        autoComplete="off"
                      />
                      <button
                        type="button"
                        onClick={() => void handleSaveKeyOnly()}
                      >
                        キーを保存
                      </button>
                    </div>
                  </div>
                )}

                <div className="form-field">
                  <label htmlFor={modelSelectId}>3. 追加するモデル名</label>
                  <div className="modal-inline-row">
                    <select
                      id={modelSelectId}
                      aria-label="推奨・取得モデル一覧"
                      value={mergedModels.includes(modelName) ? modelName : ""}
                      onChange={(e) => {
                        if (e.target.value) setModelName(e.target.value);
                      }}
                    >
                      {mergedModels.map((m) => (
                        <option key={m} value={m}>
                          {m}
                        </option>
                      ))}
                      {!mergedModels.includes(modelName) && modelName && (
                        <option value={modelName}>{modelName}</option>
                      )}
                    </select>
                    {onFetchProviderModels && kind !== "cli" && (
                      <button
                        type="button"
                        disabled={fetchingModels}
                        onClick={() => void handleFetchModels()}
                      >
                        {fetchingModels ? "取得中..." : "一覧を取得"}
                      </button>
                    )}
                  </div>
                  <div className="modal-inline-row">
                    <input
                      id={modelFilterId}
                      type="search"
                      aria-label="モデル候補を絞り込み"
                      value={modelSearch}
                      onChange={(e) => setModelSearch(e.target.value)}
                      placeholder="候補を絞り込み..."
                    />
                    <input
                      id={customModelInputId}
                      type="text"
                      aria-label="モデル名（自由入力）"
                      list={modelDatalistId}
                      value={modelName}
                      onChange={(e) => setModelName(e.target.value)}
                      placeholder="任意のモデルIDを手入力可"
                      required
                    />
                    <datalist id={modelDatalistId}>
                      {mergedModels.map((m) => (
                        <option key={m} value={m} />
                      ))}
                    </datalist>
                  </div>
                </div>

                <div className="form-field">
                  <label htmlFor={displayNameInputId}>表示名（任意）</label>
                  <input
                    id={displayNameInputId}
                    type="text"
                    value={displayName}
                    onChange={(e) => setDisplayName(e.target.value)}
                    placeholder={`未入力時は「${preset.defaultDisplayName} / ${modelName.trim() || "モデル名"}」`}
                  />
                </div>

                {kind !== "cli" && kind !== "antigravity" && (
                  <div className="form-field">
                    <label>
                      エンドポイントURL
                      <input
                        type="text"
                        value={endpointUrl}
                        onChange={(e) => setEndpointUrl(e.target.value)}
                        placeholder={preset.defaultEndpoint || "https://..."}
                      />
                    </label>
                  </div>
                )}

                {(kind === "cli" ||
                  kind === "antigravity" ||
                  kind === "open_code") && (
                  <div className="form-field">
                    <label>
                      CLIコマンド
                      {kind === "antigravity"
                        ? "（既定: agy）"
                        : "（CLI実行時のみ）"}
                      <input
                        type="text"
                        value={cliCommand}
                        onChange={(e) => setCliCommand(e.target.value)}
                        placeholder={
                          preset.defaultCliCommand ||
                          "agy / claude / codex / gemini / ollama / opencode"
                        }
                      />
                    </label>
                  </div>
                )}

                <button type="submit" className="primary-btn" disabled={saving}>
                  {saving ? "追加中..." : "モデルを追加"}
                </button>
              </form>
            </section>

            <section className="modal-section">
              <h2>
                登録済みモデル一覧（チャット＆レビューで利用可能） (
                {aiSettings.profiles.length})
              </h2>
              {aiSettings.profiles.length === 0 ? (
                <p className="muted-text">
                  まだモデルが登録されていません。上のフォームから追加してください。
                </p>
              ) : (
                <ul className="registered-model-list">
                  {aiSettings.profiles.map((p) => {
                    const isActive = p.id === aiSettings.active_profile_id;
                    const isEditing = editingProfileId === p.id;
                    return (
                      <li key={p.id} className="registered-model-item">
                        <div className="registered-model-meta">
                          {isEditing ? (
                            <input
                              type="text"
                              aria-label="表示名を編集"
                              value={editingDisplayName}
                              onChange={(e) =>
                                setEditingDisplayName(e.target.value)
                              }
                            />
                          ) : (
                            <>
                              <strong>{p.display_name}</strong>{" "}
                              <span className="muted-text">
                                ({p.model_name})
                              </span>
                              {isActive && (
                                <span className="key-saved-badge">利用中</span>
                              )}
                            </>
                          )}
                        </div>
                        <div className="modal-inline-actions">
                          {isEditing ? (
                            <>
                              <button
                                type="button"
                                onClick={async () => {
                                  const nextName =
                                    editingDisplayName.trim() || p.display_name;
                                  setEditingProfileId(null);
                                  await onUpdateSettings({
                                    ...aiSettings,
                                    profiles: aiSettings.profiles.map((x) =>
                                      x.id === p.id
                                        ? { ...x, display_name: nextName }
                                        : x,
                                    ),
                                  });
                                  setFeedback(
                                    `表示名を '${nextName}' に更新しました。`,
                                  );
                                }}
                              >
                                保存
                              </button>
                              <button
                                type="button"
                                onClick={() => setEditingProfileId(null)}
                              >
                                取消
                              </button>
                            </>
                          ) : (
                            <>
                              {!isActive && (
                                <button
                                  type="button"
                                  onClick={async () => {
                                    await onUpdateSettings({
                                      ...aiSettings,
                                      active_profile_id: p.id,
                                    });
                                    setFeedback(
                                      `'${p.display_name}' を既定モデルに設定しました。`,
                                    );
                                  }}
                                >
                                  既定にする
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={() => {
                                  setEditingProfileId(p.id);
                                  setEditingDisplayName(p.display_name);
                                }}
                              >
                                編集
                              </button>
                              <button
                                type="button"
                                onClick={async () => {
                                  // 個別モデル削除時は共有 API キーを削除しない
                                  const nextProfiles =
                                    aiSettings.profiles.filter(
                                      (x) => x.id !== p.id,
                                    );
                                  const nextActive =
                                    aiSettings.active_profile_id === p.id
                                      ? (nextProfiles[0]?.id ?? null)
                                      : aiSettings.active_profile_id;
                                  const removingReviewer =
                                    aiSettings.reviewer_profile_id === p.id;
                                  await onUpdateSettings({
                                    ...aiSettings,
                                    active_profile_id: nextActive,
                                    profiles: nextProfiles,
                                    reviewer_profile_id: removingReviewer
                                      ? null
                                      : (aiSettings.reviewer_profile_id ??
                                        null),
                                    reviewer_enabled: removingReviewer
                                      ? false
                                      : Boolean(aiSettings.reviewer_enabled),
                                  });
                                  setFeedback(
                                    `モデル '${p.display_name}' を削除しました（共有APIキーは保持されます）。`,
                                  );
                                }}
                              >
                                削除
                              </button>
                            </>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </section>
          </>
        )}

        {activeTab === "review" && (
          <>
            <section className="modal-section reviewer-settings-section">
              <h2>自動壁打ちレビュー</h2>
              <div className="modal-form">
                <label className="palette-checkbox">
                  <input
                    type="checkbox"
                    aria-label="自動壁打ちレビューを有効化"
                    checked={reviewerEnabled}
                    disabled={aiSettings.profiles.length === 0}
                    onChange={(e) => handleToggleAutoReview(e.target.checked)}
                  />
                  BlueprintFull 合格後に自動レビューを実行する
                </label>

                {!reviewerEnabled ? (
                  <p className="muted-text">
                    ※
                    手動レビューはプレビュー画面のボタンから毎回モデルを選択できます
                  </p>
                ) : (
                  <>
                    <label>
                      自動レビューに使用するモデル
                      <select
                        aria-label="レビュー用プロファイル"
                        value={reviewerProfileId}
                        onChange={(e) => setReviewerProfileId(e.target.value)}
                      >
                        <option value="">（選択してください）</option>
                        {aiSettings.profiles.map((p) => (
                          <option key={p.id} value={p.id}>
                            {p.display_name} ({p.model_name})
                          </option>
                        ))}
                      </select>
                    </label>
                    <label>
                      最大ラウンド数 (1〜2)
                      <select
                        aria-label="最大ラウンド数"
                        value={reviewerMaxRounds}
                        onChange={(e) =>
                          setReviewerMaxRounds(
                            Number(e.target.value) === 2 ? 2 : 1,
                          )
                        }
                      >
                        <option value={1}>1 ラウンド</option>
                        <option value={2}>2 ラウンド</option>
                      </select>
                    </label>
                  </>
                )}

                <button
                  type="button"
                  className="btn-secondary"
                  disabled={
                    saving || (reviewerEnabled && !reviewerProfileId.trim())
                  }
                  onClick={async () => {
                    if (reviewerEnabled && !reviewerProfileId.trim()) {
                      setFeedback(
                        "自動レビュー ON 時は使用モデルを選択してください。",
                      );
                      return;
                    }
                    setSaving(true);
                    setFeedback(null);
                    try {
                      await onUpdateSettings({
                        ...aiSettings,
                        reviewer_enabled: reviewerEnabled,
                        reviewer_profile_id: reviewerProfileId.trim() || null,
                        reviewer_max_rounds: reviewerMaxRounds === 2 ? 2 : 1,
                      });
                      setFeedback("レビュー AI 設定を保存しました。");
                    } catch (err) {
                      setFeedback(`レビュー設定保存エラー: ${String(err)}`);
                    } finally {
                      setSaving(false);
                    }
                  }}
                >
                  レビュー設定を保存
                </button>
              </div>
            </section>

            <section className="modal-section web-search-settings-section">
              <h2>Web 検索・URL 参照（既定 OFF）</h2>
              <fieldset className="web-search-fieldset">
                <legend className="muted-text">
                  外部最新情報（補助金・メーカー仕様・家具/家電実寸）の参照設定
                </legend>
                <div className="modal-form">
                  <label className="checkbox-row">
                    <input
                      type="checkbox"
                      aria-label="Web 検索を許可する"
                      checked={webSearchEnabled}
                      onChange={(e) => setWebSearchEnabled(e.target.checked)}
                    />
                    Web 検索を許可する（既定 OFF・明示オプトイン）
                  </label>

                  {webSearchEnabled && (
                    <>
                      <label className="checkbox-row">
                        <input
                          type="checkbox"
                          aria-label="プロバイダ内蔵 Web 検索を有効化"
                          checked={enableNativeSearch}
                          onChange={(e) =>
                            setEnableNativeSearch(e.target.checked)
                          }
                        />
                        プロバイダ内蔵 Web 検索を有効化（Gemini / OpenAI /
                        Anthropic。ローカル LLM では自動無効）
                      </label>

                      <label>
                        BYOK 検索プロバイダ（第2層）
                        <select
                          aria-label="BYOK 検索プロバイダ"
                          value={webSearchProvider}
                          onChange={(e) =>
                            setWebSearchProvider(
                              e.target.value as WebSearchProviderKind,
                            )
                          }
                        >
                          <option value="none">なし（ネイティブ/URL取得のみ）</option>
                          <option value="tavily">
                            Tavily Search &amp; Extract
                          </option>
                          <option value="brave">Brave Search API</option>
                        </select>
                      </label>

                      <label>
                        1 ターンあたりの検索・取得上限 (1〜3)
                        <select
                          aria-label="Web 検索呼び出し上限"
                          value={webSearchMaxCalls}
                          onChange={(e) =>
                            setWebSearchMaxCalls(Number(e.target.value))
                          }
                        >
                          <option value={1}>1 回</option>
                          <option value={2}>2 回</option>
                          <option value={3}>3 回</option>
                        </select>
                      </label>

                      <div className="web-search-key-row">
                        <label>
                          Tavily API キー（{DEFAULT_TAVILY_KEY_ID}）:{" "}
                          <span className="muted-text">
                            {configuredSecretKeys.includes(DEFAULT_TAVILY_KEY_ID)
                              ? "登録済み"
                              : "未登録"}
                          </span>
                          <div className="modal-inline-row">
                            <input
                              type="password"
                              aria-label="Tavily APIキー"
                              value={tavilyKeyInput}
                              onChange={(e) => setTavilyKeyInput(e.target.value)}
                              placeholder="tvly-..."
                              autoComplete="new-password"
                              autoCorrect="off"
                              autoCapitalize="none"
                              spellCheck={false}
                            />
                            <button
                              type="button"
                              disabled={!tavilyKeyInput.trim()}
                              onClick={async () => {
                                const raw = tavilyKeyInput.trim();
                                setTavilyKeyInput("");
                                if (!raw) return;
                                try {
                                  await onStoreApiKey(DEFAULT_TAVILY_KEY_ID, raw);
                                  setFeedback(
                                    "Tavily APIキーを暗号化ストアへ保存しました。",
                                  );
                                } catch (err) {
                                  setFeedback(`保存エラー: ${String(err)}`);
                                }
                              }}
                            >
                              Tavily 保存
                            </button>
                            {configuredSecretKeys.includes(
                              DEFAULT_TAVILY_KEY_ID,
                            ) && (
                              <button
                                type="button"
                                onClick={() =>
                                  void handleRequestDeleteKey(
                                    DEFAULT_TAVILY_KEY_ID,
                                  )
                                }
                              >
                                Tavily 削除
                              </button>
                            )}
                          </div>
                        </label>
                      </div>

                      <div className="web-search-key-row">
                        <label>
                          Brave Search API キー（{DEFAULT_BRAVE_KEY_ID}）:{" "}
                          <span className="muted-text">
                            {configuredSecretKeys.includes(DEFAULT_BRAVE_KEY_ID)
                              ? "登録済み"
                              : "未登録"}
                          </span>
                          <div className="modal-inline-row">
                            <input
                              type="password"
                              aria-label="Brave Search APIキー"
                              value={braveKeyInput}
                              onChange={(e) => setBraveKeyInput(e.target.value)}
                              placeholder="BSA..."
                              autoComplete="new-password"
                              autoCorrect="off"
                              autoCapitalize="none"
                              spellCheck={false}
                            />
                            <button
                              type="button"
                              disabled={!braveKeyInput.trim()}
                              onClick={async () => {
                                const raw = braveKeyInput.trim();
                                setBraveKeyInput("");
                                if (!raw) return;
                                try {
                                  await onStoreApiKey(DEFAULT_BRAVE_KEY_ID, raw);
                                  setFeedback(
                                    "Brave Search APIキーを暗号化ストアへ保存しました。",
                                  );
                                } catch (err) {
                                  setFeedback(`保存エラー: ${String(err)}`);
                                }
                              }}
                            >
                              Brave 保存
                            </button>
                            {configuredSecretKeys.includes(
                              DEFAULT_BRAVE_KEY_ID,
                            ) && (
                              <button
                                type="button"
                                onClick={() =>
                                  void handleRequestDeleteKey(
                                    DEFAULT_BRAVE_KEY_ID,
                                  )
                                }
                              >
                                Brave 削除
                              </button>
                            )}
                          </div>
                        </label>
                      </div>
                    </>
                  )}

                  <button
                    type="button"
                    className="btn-secondary"
                    disabled={saving}
                    onClick={async () => {
                      setSaving(true);
                      setFeedback(null);
                      try {
                        const clampedCalls = Math.min(
                          3,
                          Math.max(1, Math.round(webSearchMaxCalls)),
                        );
                        await onUpdateSettings({
                          ...aiSettings,
                          web_search: {
                            enabled: webSearchEnabled,
                            enable_provider_native_search:
                              webSearchEnabled && enableNativeSearch,
                            search_provider: webSearchProvider,
                            tavily_secret_ref: configuredSecretKeys.includes(
                              DEFAULT_TAVILY_KEY_ID,
                            )
                              ? { key_id: DEFAULT_TAVILY_KEY_ID }
                              : (aiSettings.web_search?.tavily_secret_ref ??
                                null),
                            brave_secret_ref: configuredSecretKeys.includes(
                              DEFAULT_BRAVE_KEY_ID,
                            )
                              ? { key_id: DEFAULT_BRAVE_KEY_ID }
                              : (aiSettings.web_search?.brave_secret_ref ??
                                null),
                            max_calls_per_turn: clampedCalls,
                          },
                        });
                        setFeedback("Web 検索設定を保存しました。");
                      } catch (err) {
                        setFeedback(`Web 検索設定保存エラー: ${String(err)}`);
                      } finally {
                        setSaving(false);
                      }
                    }}
                  >
                    Web 検索設定を保存
                  </button>
                </div>
              </fieldset>
            </section>

            <section className="modal-section">
              <h2>ツール実行・外部 MCP 連携（008）</h2>
              <div className="modal-form">
                <label>
                  最大生成・編集ステップ数（3〜20、既定 10）
                  <input
                    type="number"
                    min={3}
                    max={20}
                    value={aiSettings.max_tool_steps ?? 10}
                    onChange={(e) => {
                      const next = Math.min(
                        20,
                        Math.max(3, Math.round(Number(e.target.value) || 10)),
                      );
                      void onUpdateSettings({
                        ...aiSettings,
                        max_tool_steps: next,
                      });
                    }}
                  />
                </label>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={Boolean(aiSettings.external_mcp_enabled)}
                    onChange={(e) => {
                      void onUpdateSettings({
                        ...aiSettings,
                        external_mcp_enabled: e.target.checked,
                      });
                    }}
                  />
                  外部 MCP 連携を受け入れる（ローカル限定・既定 OFF）
                </label>
                {aiSettings.external_mcp_enabled && (
                  <div className="mcp-connect-hint">
                    <small>接続コマンド例:</small>
                    <pre>{`hap-mcp --attach-gui\nhap-mcp --project "<path.hap-savefile>"`}</pre>
                  </div>
                )}
              </div>
            </section>

            <section className="modal-section">
              <h2>詳細設定・暗号化ストア管理</h2>
              <div className="modal-form">
                <label>
                  タイムアウト秒数 (10〜600)
                  <input
                    type="number"
                    min={10}
                    max={600}
                    value={timeoutSecs}
                    onChange={(e) => setTimeoutSecs(Number(e.target.value))}
                  />
                </label>
                <label>
                  最大自動リトライ回数 (0〜2)
                  <input
                    type="number"
                    min={0}
                    max={2}
                    value={maxRetries}
                    onChange={(e) => setMaxRetries(Number(e.target.value))}
                  />
                </label>
                <button
                  type="button"
                  className="btn-secondary"
                  disabled={saving}
                  onClick={async () => {
                    const clampedTimeout = Math.min(
                      600,
                      Math.max(10, Math.round(timeoutSecs)),
                    );
                    const clampedRetries = Math.min(
                      2,
                      Math.max(0, Math.round(maxRetries)),
                    );
                    setSaving(true);
                    setFeedback(null);
                    try {
                      await onUpdateSettings({
                        ...aiSettings,
                        max_retries: clampedRetries,
                        profiles: aiSettings.profiles.map((p) => ({
                          ...p,
                          timeout_secs: clampedTimeout,
                        })),
                      });
                      setFeedback("詳細設定（タイムアウト・リトライ回数）を保存しました。");
                    } catch (err) {
                      setFeedback(`詳細設定保存エラー: ${String(err)}`);
                    } finally {
                      setSaving(false);
                    }
                  }}
                >
                  詳細設定を保存
                </button>
              </div>

              {onSetVaultPassphrase && vaultStatus !== "unavailable" && (
                <div className="secret-list">
                  <strong>暗号化ストア パスフレーズ保護 (Argon2id):</strong>
                  <div className="modal-inline-row">
                    <input
                      type="password"
                      aria-label="新しいVaultパスフレーズ"
                      value={passphraseInput}
                      onChange={(e) => setPassphraseInput(e.target.value)}
                      placeholder="アプリ独自パスフレーズを設定"
                      autoComplete="new-password"
                    />
                    <button
                      type="button"
                      onClick={async () => {
                        const pass = passphraseInput;
                        setPassphraseInput("");
                        if (!pass) return;
                        try {
                          await onSetVaultPassphrase(pass);
                          setFeedback(
                            "Argon2id パスフレーズ保護を有効化し、OS資格情報ストアからマスター鍵を削除しました。",
                          );
                        } catch (err) {
                          setFeedback(
                            `パスフレーズ設定エラー: ${String(err)}`,
                          );
                        }
                      }}
                    >
                      パスフレーズ保護を有効化
                    </button>
                    {vaultStatus === "passphrase_unlocked" && (
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            await onSetVaultPassphrase(null);
                            setFeedback(
                              "OS保護マスター鍵モードへ戻しました。",
                            );
                          } catch (err) {
                            setFeedback(`モード変更エラー: ${String(err)}`);
                          }
                        }}
                      >
                        OSマスター鍵へ戻す
                      </button>
                    )}
                  </div>
                </div>
              )}

              <div className="secret-list">
                <strong>Vault内キーID一覧:</strong>
                {configuredSecretKeys.length === 0 ? (
                  <span className="muted-text"> なし</span>
                ) : (
                  <ul>
                    {configuredSecretKeys.map((k) => (
                      <li key={k}>
                        <span>{k}</span>
                        <button
                          type="button"
                          onClick={() => void handleRequestDeleteKey(k)}
                        >
                          削除
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            </section>
          </>
        )}
      </div>
    </dialog>
  );
}
