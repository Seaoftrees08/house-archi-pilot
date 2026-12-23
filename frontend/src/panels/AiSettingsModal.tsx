import { useEffect, useId, useMemo, useRef, useState } from "react";
import type {
  AiSettings,
  ProviderKind,
  ProviderProfile,
  VaultStatusMode,
} from "../api/types";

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
  gemini: {
    kind: "gemini",
    label: "Google Gemini",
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

function defaultProfileIdForKind(kind: ProviderKind): string {
  return `${kind.replace(/_/g, "-")}-default`;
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
  const passphraseInputId = useId();

  const activeProfile =
    aiSettings.profiles.find((p) => p.id === aiSettings.active_profile_id) ??
    aiSettings.profiles[0] ??
    null;

  const initialKind: ProviderKind = activeProfile?.kind ?? "open_ai";
  const initialPreset = PROVIDER_PRESETS[initialKind];

  const [kind, setKind] = useState<ProviderKind>(initialKind);
  const [profileId, setProfileId] = useState(
    activeProfile?.id ?? defaultProfileIdForKind(initialKind),
  );
  const [keyId, setKeyId] = useState(
    activeProfile?.secret_ref?.key_id ?? initialPreset.defaultKeyId,
  );
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [displayName, setDisplayName] = useState(
    activeProfile?.display_name ?? initialPreset.defaultDisplayName,
  );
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
  const [timeoutSecs, setTimeoutSecs] = useState(
    activeProfile?.timeout_secs ?? 180,
  );
  const [passphraseInput, setPassphraseInput] = useState("");
  const [feedback, setFeedback] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setMaxRetries(aiSettings.max_retries);
    setReviewerEnabled(Boolean(aiSettings.reviewer_enabled));
    setReviewerProfileId(aiSettings.reviewer_profile_id ?? "");
    setReviewerMaxRounds(aiSettings.reviewer_max_rounds ?? 1);
  }, [
    aiSettings.max_retries,
    aiSettings.reviewer_enabled,
    aiSettings.reviewer_profile_id,
    aiSettings.reviewer_max_rounds,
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
  }, [fetchedModelsByKind, kind, modelName, modelSearch, preset.recommendedModels]);

  const effectiveKeyId = keyId.trim() || preset.defaultKeyId;
  const hasStoredKey = configuredSecretKeys.includes(effectiveKeyId);

  const applyPresetDefaults = (nextKind: ProviderKind) => {
    const existing = aiSettings.profiles.find((p) => p.kind === nextKind);
    const nextPreset = PROVIDER_PRESETS[nextKind];
    setKind(nextKind);
    setModelSearch("");
    if (existing) {
      setProfileId(existing.id);
      setDisplayName(existing.display_name);
      setModelName(existing.model_name);
      setEndpointUrl(existing.endpoint_url ?? nextPreset.defaultEndpoint);
      setCliCommand(existing.cli_command ?? nextPreset.defaultCliCommand);
      setKeyId(existing.secret_ref?.key_id ?? nextPreset.defaultKeyId);
      setTimeoutSecs(existing.timeout_secs);
    } else {
      setProfileId(defaultProfileIdForKind(nextKind));
      setDisplayName(nextPreset.defaultDisplayName);
      setModelName(nextPreset.recommendedModels[0] ?? "");
      setEndpointUrl(nextPreset.defaultEndpoint);
      setCliCommand(nextPreset.defaultCliCommand);
      setKeyId(nextPreset.defaultKeyId);
      setTimeoutSecs(180);
    }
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
      const existingId = aiSettings.profiles.some((p) => p.id === profileId)
        ? profileId
        : null;
      const models = await onFetchProviderModels(
        kind,
        endpointUrl.trim() || null,
        existingId,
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
      <div className="modal-content">
        <div className="modal-header">
          <h1 id="ai-settings-title">AI プロバイダ・BYOK 設定</h1>
          <button type="button" onClick={onClose}>
            閉じる
          </button>
        </div>

        <div className="vault-status-pill" aria-live="polite">
          <span>暗号化ストア: {vaultStatusLabel(vaultStatus)}</span>
        </div>

        {feedback && (
          <div className="info-banner" role="status" aria-live="polite">
            {feedback}
          </div>
        )}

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
          <h2>クイック設定（3ステップ）</h2>
          <form
            className="modal-form"
            onSubmit={async (e) => {
              e.preventDefault();
              if (saving) return;
              const rawKey = apiKeyInput;
              setApiKeyInput("");
              const trimmedProfileId =
                profileId.trim() || defaultProfileIdForKind(kind);
              const resolvedKeyId =
                keyId.trim() || `${trimmedProfileId}_key`;
              const needsSecret =
                preset.requiresKey || Boolean(rawKey) || configuredSecretKeys.includes(resolvedKeyId);

              setSaving(true);
              try {
                if (rawKey) {
                  await onStoreApiKey(resolvedKeyId, rawKey);
                }
                const newProfile: ProviderProfile = {
                  id: trimmedProfileId,
                  kind,
                  display_name: displayName.trim() || preset.defaultDisplayName,
                  model_name: modelName.trim(),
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
                        ? cliCommand.trim() || preset.defaultCliCommand || null
                        : null,
                  cli_args: [],
                  secret_ref:
                    kind === "cli" || kind === "antigravity" || !needsSecret
                      ? null
                      : { key_id: resolvedKeyId },
                  timeout_secs: Math.min(
                    600,
                    Math.max(10, Math.round(timeoutSecs)),
                  ),
                };
                const remaining = aiSettings.profiles.filter(
                  (p) => p.id !== newProfile.id,
                );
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
                await onUpdateSettings({
                  ...aiSettings,
                  active_profile_id: newProfile.id,
                  profiles: [...remaining, newProfile],
                  registered_secret_keys: nextRegisteredKeys,
                  max_retries: Math.min(2, Math.max(0, Math.round(maxRetries))),
                  reviewer_enabled: reviewerProfileId.trim() ? reviewerEnabled : false,
                  reviewer_profile_id: reviewerProfileId.trim() || null,
                  reviewer_max_rounds: reviewerMaxRounds === 2 ? 2 : 1,
                });
                setFeedback(
                  `プロバイダ '${newProfile.display_name}' (${newProfile.model_name}) を保存して有効化しました。`,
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
                {(Object.keys(PROVIDER_PRESETS) as ProviderKind[]).map((k) => (
                  <option key={k} value={k}>
                    {PROVIDER_PRESETS[k].label}
                  </option>
                ))}
              </select>
            </div>

            {kind === "antigravity" && (
              <div className="info-banner">
                公式 <code>agy</code> CLI（事前に <code>agy</code> でサインイン済みのアカウント）を公式ヘッドレスモード（<code>--sandbox</code> / <code>stream-json</code>）で呼び出します。APIキーや非公式プロキシURLは不要です。
              </div>
            )}

            {kind !== "cli" && kind !== "antigravity" && (
              <div className="form-field">
                <label htmlFor={apiKeyInputId}>
                  2. APIキー{" "}
                  {hasStoredKey ? (
                    <span className="key-saved-badge">保存済み</span>
                  ) : !preset.requiresKey ? (
                    <span className="muted-text">（ローカル実行時は省略可）</span>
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
                  <button type="button" onClick={() => void handleSaveKeyOnly()}>
                    キーを保存
                  </button>
                </div>
              </div>
            )}

            <div className="form-field">
              <label htmlFor={modelSelectId}>3. モデル名</label>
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
                  CLIコマンド{kind === "antigravity" ? "（既定: agy）" : "（CLI実行時のみ）"}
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
              {saving ? "保存中..." : "保存して有効化"}
            </button>
          </form>
        </section>

        <section className="modal-section reviewer-settings-section">
          <h2>レビュー AI（客観レビュー）</h2>
          <div className="modal-form">
            <label>
              レビュー用プロファイル
              <select
                aria-label="レビュー用プロファイル"
                value={reviewerProfileId}
                onChange={(e) => {
                  const next = e.target.value;
                  setReviewerProfileId(next);
                  if (!next.trim()) {
                    setReviewerEnabled(false);
                  }
                }}
              >
                <option value="">なし（未設定）</option>
                {aiSettings.profiles.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.display_name} ({p.model_name})
                  </option>
                ))}
              </select>
            </label>
            <label className="palette-checkbox">
              <input
                type="checkbox"
                aria-label="自動壁打ちレビューを有効化"
                checked={Boolean(reviewerProfileId.trim()) && reviewerEnabled}
                disabled={!reviewerProfileId.trim()}
                onChange={(e) => setReviewerEnabled(e.target.checked)}
              />
              自動壁打ちレビューを有効化（BlueprintFull 合格後に自動実行）
            </label>
            <label>
              最大ラウンド数 (1〜2)
              <select
                aria-label="最大ラウンド数"
                value={reviewerMaxRounds}
                onChange={(e) => setReviewerMaxRounds(Number(e.target.value) === 2 ? 2 : 1)}
              >
                <option value={1}>1 ラウンド</option>
                <option value={2}>2 ラウンド</option>
              </select>
            </label>
            <button
              type="button"
              className="btn-secondary"
              disabled={saving}
              onClick={async () => {
                setSaving(true);
                setFeedback(null);
                try {
                  await onUpdateSettings({
                    ...aiSettings,
                    reviewer_enabled: reviewerProfileId.trim() ? reviewerEnabled : false,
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

        <details className="modal-details">
          <summary>詳細設定・登録済みプロファイル・暗号化ストア管理</summary>
          <div className="modal-details-body">
            <div className="modal-form">
              <label>
                プロファイルID
                <input
                  type="text"
                  value={profileId}
                  onChange={(e) => setProfileId(e.target.value)}
                />
              </label>
              <label>
                表示名
                <input
                  type="text"
                  value={displayName}
                  onChange={(e) => setDisplayName(e.target.value)}
                />
              </label>
              <label>
                内部キーID（自動管理）
                <input
                  type="text"
                  value={keyId}
                  onChange={(e) => setKeyId(e.target.value)}
                />
              </label>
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
            </div>

            {aiSettings.profiles.length > 0 && (
              <div className="secret-list">
                <strong>登録済みプロファイル:</strong>
                <ul>
                  {aiSettings.profiles.map((p) => (
                    <li key={p.id}>
                      <span>
                        {p.display_name} ({p.model_name})
                        {p.id === aiSettings.active_profile_id ? " [利用中]" : ""}
                      </span>
                      <div className="modal-inline-actions">
                        <button
                          type="button"
                          onClick={async () => {
                            setKind(p.kind);
                            setProfileId(p.id);
                            setDisplayName(p.display_name);
                            setModelName(p.model_name);
                            setEndpointUrl(p.endpoint_url ?? "");
                            setCliCommand(p.cli_command ?? "");
                            setKeyId(
                              p.secret_ref?.key_id ??
                                PROVIDER_PRESETS[p.kind].defaultKeyId,
                            );
                            setTimeoutSecs(p.timeout_secs);
                            await onUpdateSettings({
                              ...aiSettings,
                              active_profile_id: p.id,
                            });
                            setFeedback(`'${p.display_name}' を有効化しました。`);
                          }}
                        >
                          切替
                        </button>
                        <button
                          type="button"
                          onClick={async () => {
                            const nextProfiles = aiSettings.profiles.filter(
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
                                : (aiSettings.reviewer_profile_id ?? null),
                              reviewer_enabled: removingReviewer
                                ? false
                                : Boolean(aiSettings.reviewer_enabled),
                            });
                            setFeedback(`プロファイル '${p.display_name}' を削除しました。`);
                          }}
                        >
                          削除
                        </button>
                      </div>
                    </li>
                  ))}
                </ul>
              </div>
            )}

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
                        setFeedback(`パスフレーズ設定エラー: ${String(err)}`);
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
                          setFeedback("OS保護マスター鍵モードへ戻しました。");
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
                        onClick={async () => {
                          try {
                            await onDeleteApiKey(k);
                            setFeedback(`キーID '${k}' を削除しました。`);
                          } catch (err) {
                            setFeedback(`削除エラー: ${String(err)}`);
                          }
                        }}
                      >
                        削除
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        </details>
      </div>
    </dialog>
  );
}
