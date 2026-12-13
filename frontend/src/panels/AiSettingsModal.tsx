import { useEffect, useRef, useState } from "react";
import type { AiSettings, ProviderKind, ProviderProfile } from "../api/types";

interface AiSettingsModalProps {
  open: boolean;
  aiSettings: AiSettings;
  configuredSecretKeys: string[];
  onClose: () => void;
  onUpdateSettings: (settings: AiSettings) => Promise<void>;
  onStoreApiKey: (keyId: string, apiKey: string) => Promise<void>;
  onDeleteApiKey: (keyId: string) => Promise<void>;
}

export function AiSettingsModal({
  open,
  aiSettings,
  configuredSecretKeys,
  onClose,
  onUpdateSettings,
  onStoreApiKey,
  onDeleteApiKey,
}: AiSettingsModalProps) {
  const dialogRef = useRef<HTMLDialogElement | null>(null);

  const [keyId, setKeyId] = useState("openai_key");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [profileId, setProfileId] = useState("openai-default");
  const [kind, setKind] = useState<ProviderKind>("open_ai");
  const [displayName, setDisplayName] = useState("OpenAI Default");
  const [modelName, setModelName] = useState("gpt-4o-mini");
  const [endpointUrl, setEndpointUrl] = useState("");
  const [cliCommand, setCliCommand] = useState("");
  const [maxRetries, setMaxRetries] = useState(aiSettings.max_retries);
  const [timeoutSecs, setTimeoutSecs] = useState(180);
  const [feedback, setFeedback] = useState<string | null>(null);

  useEffect(() => {
    setMaxRetries(aiSettings.max_retries);
  }, [aiSettings.max_retries]);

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
      // モーダル閉鎖時は未送信の平文 API キー入力も確実に破棄する
      setApiKeyInput("");
      if (dlg.open) {
        if (typeof dlg.close === "function") {
          dlg.close();
        } else {
          dlg.removeAttribute("open");
        }
      }
    }
  }, [open]);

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
          <h1 id="ai-settings-title">BYOK AI プロバイダ・資格情報設定</h1>
          <button type="button" onClick={onClose}>
            閉じる
          </button>
        </div>

        {feedback && <div className="info-banner">{feedback}</div>}

        <section className="modal-section">
          <h2>1. OS資格情報ストアへ API キー登録（平文は設定JSONに保存しません）</h2>
          <form
            className="modal-form"
            onSubmit={async (e) => {
              e.preventDefault();
              const trimmedKeyId = keyId.trim();
              const rawValue = apiKeyInput;
              // 送信直前に必ず入力欄を空にし、React state に平文を残さない
              setApiKeyInput("");
              if (!trimmedKeyId || !rawValue) return;
              try {
                await onStoreApiKey(trimmedKeyId, rawValue);
                setFeedback(`キーID '${trimmedKeyId}' をOS資格情報ストアへ登録しました。`);
              } catch (err) {
                setFeedback(`登録エラー: ${String(err)}`);
              }
            }}
          >
            <label>
              キーID
              <input
                type="text"
                value={keyId}
                onChange={(e) => setKeyId(e.target.value)}
                placeholder="例: openai_key"
              />
            </label>
            <label>
              APIキー
              <input
                type="password"
                aria-label="APIキー値"
                value={apiKeyInput}
                onChange={(e) => setApiKeyInput(e.target.value)}
                placeholder="OS資格情報ストアに直接保存"
              />
            </label>
            <button type="submit">キーを保存</button>
          </form>

          <div className="secret-list">
            <strong>登録済みキーID:</strong>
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
        </section>

        <section className="modal-section">
          <h2>2. プロバイダプロファイル追加・切替</h2>
          <form
            className="modal-form"
            onSubmit={async (e) => {
              e.preventDefault();
              const newProfile: ProviderProfile = {
                id: profileId.trim(),
                kind,
                display_name: displayName.trim() || profileId.trim(),
                model_name: modelName.trim(),
                endpoint_url: endpointUrl.trim() ? endpointUrl.trim() : null,
                cli_command: kind === "cli" && cliCommand.trim() ? cliCommand.trim() : null,
                cli_args: [],
                secret_ref:
                  kind === "local_llm" || kind === "cli" || !keyId.trim()
                    ? null
                    : { key_id: keyId.trim() },
                timeout_secs: Math.min(600, Math.max(10, Math.round(timeoutSecs))),
              };
              const remaining = aiSettings.profiles.filter(
                (p) => p.id !== newProfile.id,
              );
              try {
                await onUpdateSettings({
                  ...aiSettings,
                  active_profile_id: newProfile.id,
                  profiles: [...remaining, newProfile],
                  max_retries: Math.min(2, Math.max(0, Math.round(maxRetries))),
                });
                setFeedback(`プロファイル '${newProfile.id}' を有効化しました。`);
              } catch (err) {
                setFeedback(`設定更新エラー: ${String(err)}`);
              }
            }}
          >
            <label>
              プロファイルID
              <input
                type="text"
                value={profileId}
                onChange={(e) => setProfileId(e.target.value)}
              />
            </label>
            <label>
              種別
              <select
                value={kind}
                onChange={(e) => setKind(e.target.value as ProviderKind)}
              >
                <option value="open_ai">OpenAI</option>
                <option value="anthropic">Anthropic</option>
                <option value="gemini">Google Gemini</option>
                <option value="open_router">OpenRouter</option>
                <option value="local_llm">ローカルLLM (ループバック限定)</option>
                <option value="cli">ローカルCLI</option>
              </select>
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
              モデル名
              <input
                type="text"
                value={modelName}
                onChange={(e) => setModelName(e.target.value)}
              />
            </label>
            <label>
              エンドポイントURL（ローカルLLM / 互換API用）
              <input
                type="text"
                value={endpointUrl}
                onChange={(e) => setEndpointUrl(e.target.value)}
                placeholder="http://localhost:11434/v1"
              />
            </label>
            {kind === "cli" && (
              <label>
                CLIコマンド
                <input
                  type="text"
                  value={cliCommand}
                  onChange={(e) => setCliCommand(e.target.value)}
                  placeholder="claude / codex / gemini / ollama"
                />
              </label>
            )}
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
            <button type="submit">プロファイルを保存して有効化</button>
          </form>
        </section>
      </div>
    </dialog>
  );
}
