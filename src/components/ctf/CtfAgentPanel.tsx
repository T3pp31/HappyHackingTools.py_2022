import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AGENT_DEFAULTS } from "../../config/defaults";
import {
  AGENT_QUICK_PROMPTS,
  buildAgentConversationHistory,
  buildCtfAgentContext,
  findMatchingTransformId,
  formatAgentResponseForHistory,
  formatStorageBackendLabel,
  isEndpointMismatchError,
  isLocalAgentEndpoint,
  MAX_DISPLAYED_AGENT_EXCHANGES,
} from "../../features/ctf/agent";
import { CTF_TRANSFORMS } from "../../features/ctf/transforms";
import type { CtfWorkspace } from "../../features/ctf/types";
import type {
  AgentSettingsStatus,
  CtfAgentCandidateGroup,
  CtfAgentResponse,
} from "../../types";

interface AgentExchange {
  id: string;
  prompt: string;
  response: CtfAgentResponse;
  recorded: boolean;
}

export interface CtfAgentPanelProps {
  workspace: CtfWorkspace;
  inputText: string;
  detectedCandidates: CtfAgentCandidateGroup[];
  latestTransformName: string | null;
  latestTransformOutput: string | null;
  onSelectTransform: (transformId: string) => void;
  onRecordAdvice: (entry: {
    name: string;
    inputSummary: string;
    outputSummary: string;
    notes: string;
  }) => void;
}

const DEFAULT_SETTINGS_STATUS: AgentSettingsStatus = {
  base_url: AGENT_DEFAULTS.baseUrl,
  model: AGENT_DEFAULTS.model,
  has_api_key: false,
  api_key_hint: null,
  storage_backend: "none",
};

const getErrorMessage = (error: unknown, fallback: string): string => {
  if (typeof error === "string" && error.trim()) return error;
  if (error instanceof Error && error.message.trim()) return error.message;
  return fallback;
};

interface AgentExchangeCardProps {
  exchange: AgentExchange;
  onApplyTransform: (transformId: string, label: string) => void;
  onRecordExchange: (exchange: AgentExchange) => void;
}

const AgentExchangeCard = React.memo<AgentExchangeCardProps>(
  ({ exchange, onApplyTransform, onRecordExchange }) => (
    <article style={responseCardStyle}>
      <div style={exchangeHeaderStyle}>
        <strong style={{ fontSize: "13px" }}>Q: {exchange.prompt}</strong>
        <span style={mutedStyle}>Model: {exchange.response.model}</span>
      </div>

      <div style={responseSectionStyle}>
        <div style={responseLabelStyle}>要約</div>
        <p style={responseBodyStyle}>{exchange.response.summary}</p>
      </div>

      {exchange.response.suggested_transforms.length > 0 && (
        <div style={responseSectionStyle}>
          <div style={responseLabelStyle}>変換候補</div>
          <ul style={structuredListStyle}>
            {exchange.response.suggested_transforms.map((suggestion, index) => {
              const matchedId = findMatchingTransformId(suggestion, CTF_TRANSFORMS);
              return (
                <li key={`${suggestion.label}-${index}`} style={structuredItemStyle}>
                  <div style={transformRowStyle}>
                    <div>
                      <strong>{suggestion.label}</strong>
                      {suggestion.reason && (
                        <p style={itemDetailStyle}>{suggestion.reason}</p>
                      )}
                    </div>
                    {matchedId && (
                      <button
                        type="button"
                        onClick={() => onApplyTransform(matchedId, suggestion.label)}
                        style={smallActionButtonStyle}
                      >
                        この変換を選択
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {exchange.response.next_steps.length > 0 && (
        <div style={responseSectionStyle}>
          <div style={responseLabelStyle}>次の調査手順</div>
          <ol style={orderedListStyle}>
            {exchange.response.next_steps.map((step, index) => (
              <li key={`${step}-${index}`} style={{ marginBottom: "4px" }}>
                {step}
              </li>
            ))}
          </ol>
        </div>
      )}

      {exchange.response.flag_interpretations.length > 0 && (
        <div style={responseSectionStyle}>
          <div style={responseLabelStyle}>flag候補の解釈</div>
          <ul style={structuredListStyle}>
            {exchange.response.flag_interpretations.map((item, index) => (
              <li key={`${item.candidate}-${index}`} style={structuredItemStyle}>
                <code style={codeInlineStyle}>{item.candidate}</code>
                <p style={itemDetailStyle}>{item.assessment}</p>
              </li>
            ))}
          </ul>
        </div>
      )}

      {exchange.response.notes_for_writeup && (
        <div style={responseSectionStyle}>
          <div style={responseLabelStyle}>Writeup メモ候補</div>
          <p style={responseBodyStyle}>{exchange.response.notes_for_writeup}</p>
        </div>
      )}

      <div style={buttonRowStyle}>
        <button
          type="button"
          disabled={exchange.recorded}
          onClick={() => onRecordExchange(exchange)}
          style={secondaryButtonStyle}
        >
          {exchange.recorded ? "操作履歴に記録済み" : "操作履歴に記録"}
        </button>
      </div>
    </article>
  ),
);

export const CtfAgentPanel: React.FC<CtfAgentPanelProps> = ({
  workspace,
  inputText,
  detectedCandidates,
  latestTransformName,
  latestTransformOutput,
  onSelectTransform,
  onRecordAdvice,
}) => {
  const [settings, setSettings] = useState<AgentSettingsStatus>(DEFAULT_SETTINGS_STATUS);
  const [baseUrlInput, setBaseUrlInput] = useState<string>(AGENT_DEFAULTS.baseUrl);
  const [modelInput, setModelInput] = useState<string>(AGENT_DEFAULTS.model);
  const [apiKeyInput, setApiKeyInput] = useState<string>("");
  const [settingsOpen, setSettingsOpen] = useState<boolean>(true);
  const [savingSettings, setSavingSettings] = useState<boolean>(false);
  const [settingsMessage, setSettingsMessage] = useState<string | null>(null);
  const [settingsError, setSettingsError] = useState<string | null>(null);

  const [prompt, setPrompt] = useState<string>("");
  const [asking, setAsking] = useState<boolean>(false);
  const [askError, setAskError] = useState<string | null>(null);
  const [exchanges, setExchanges] = useState<AgentExchange[]>([]);
  const [appliedTransformNotice, setAppliedTransformNotice] = useState<string | null>(null);
  const conversationGenerationRef = useRef<number>(0);
  const isMountedRef = useRef<boolean>(true);

  const candidateCount = useMemo(
    () => detectedCandidates.reduce((total, group) => total + group.values.length, 0),
    [detectedCandidates],
  );
  const isLocalEndpoint = useMemo(
    () => isLocalAgentEndpoint(settings.base_url),
    [settings.base_url],
  );

  const invalidateConversation = useCallback(() => {
    conversationGenerationRef.current += 1;
    setExchanges([]);
    setAsking(false);
    setAskError(null);
    setAppliedTransformNotice(null);
  }, []);

  useEffect(() => {
    let active = true;
    isMountedRef.current = true;
    invoke<AgentSettingsStatus>("get_agent_settings")
      .then((loaded) => {
        if (!active) return;
        setSettings(loaded);
        setBaseUrlInput(loaded.base_url);
        setModelInput(loaded.model);
        if (loaded.has_api_key) {
          setSettingsOpen(false);
        }
      })
      .catch((error) => {
        if (!active) return;
        setSettingsError(
          getErrorMessage(error, "AI設定の読み込みに失敗しました。"),
        );
      });

    return () => {
      active = false;
      isMountedRef.current = false;
      conversationGenerationRef.current += 1;
    };
  }, []);

  const handleSaveSettings = async (event: React.FormEvent) => {
    event.preventDefault();
    setSavingSettings(true);
    setSettingsMessage(null);
    setSettingsError(null);

    try {
      const trimmedKey = apiKeyInput.trim();
      const updated = await invoke<AgentSettingsStatus>("save_agent_settings", {
        baseUrl: baseUrlInput,
        model: modelInput,
        apiKey: trimmedKey.length > 0 ? trimmedKey : null,
      });
      const endpointChanged = updated.base_url !== settings.base_url;
      setSettings(updated);
      setBaseUrlInput(updated.base_url);
      setModelInput(updated.model);
      setApiKeyInput("");
      if (endpointChanged) {
        invalidateConversation();
      }
      setSettingsMessage(
        endpointChanged
          ? "AI設定を保存しました（接続先変更のため会話履歴をクリアしました）。"
          : "AI設定を保存しました。",
      );
    } catch (error) {
      setSettingsError(getErrorMessage(error, "AI設定の保存に失敗しました。"));
    } finally {
      setSavingSettings(false);
    }
  };

  const handleDeleteApiKey = async () => {
    setSavingSettings(true);
    setSettingsMessage(null);
    setSettingsError(null);

    try {
      const updated = await invoke<AgentSettingsStatus>("delete_agent_api_key");
      setSettings(updated);
      setApiKeyInput("");
      setSettingsMessage("保存済みのAPIキーを削除しました。");
    } catch (error) {
      setSettingsError(getErrorMessage(error, "APIキーの削除に失敗しました。"));
    } finally {
      setSavingSettings(false);
    }
  };

  const handleResetSettings = async () => {
    setSavingSettings(true);
    setSettingsMessage(null);
    setSettingsError(null);

    try {
      const updated = await invoke<AgentSettingsStatus>("reset_agent_settings");
      const endpointChanged = updated.base_url !== settings.base_url;
      setSettings(updated);
      setBaseUrlInput(updated.base_url);
      setModelInput(updated.model);
      setApiKeyInput("");
      if (endpointChanged) {
        invalidateConversation();
      }
      setSettingsMessage("AI設定を初期値に戻しました。");
    } catch (error) {
      setSettingsError(getErrorMessage(error, "AI設定の初期化に失敗しました。"));
    } finally {
      setSavingSettings(false);
    }
  };

  const submitPrompt = async (promptText: string, clearDraft: boolean) => {
    const trimmedPrompt = promptText.trim();
    if (!trimmedPrompt) {
      setAskError("AIへの質問を入力してください。");
      return;
    }

    setAsking(true);
    setAskError(null);
    setAppliedTransformNotice(null);

    const requestGeneration = conversationGenerationRef.current;
    const history = buildAgentConversationHistory(exchanges);

    const context = buildCtfAgentContext({
      workspace,
      inputText,
      detectedCandidates,
      latestTransformName,
      latestTransformOutput,
      availableTransforms: CTF_TRANSFORMS,
    });

    try {
      const response = await invoke<CtfAgentResponse>("ask_ctf_agent", {
        request: {
          prompt: trimmedPrompt,
          context,
          history,
          expected_base_url: settings.base_url,
        },
      });
      if (conversationGenerationRef.current !== requestGeneration) {
        return;
      }
      setExchanges((current) =>
        [
          {
            id: `agent-${Date.now().toString(36)}-${current.length}`,
            prompt: trimmedPrompt,
            response,
            recorded: false,
          },
          ...current,
        ].slice(0, MAX_DISPLAYED_AGENT_EXCHANGES),
      );
      if (clearDraft) {
        setPrompt((current) => (current === promptText ? "" : current));
      }
    } catch (error) {
      if (conversationGenerationRef.current !== requestGeneration) {
        return;
      }
      const message = getErrorMessage(error, "AIへの相談に失敗しました。");
      if (isEndpointMismatchError(message)) {
        invalidateConversation();
        try {
          const reloaded = await invoke<AgentSettingsStatus>("get_agent_settings");
          if (isMountedRef.current) {
            setSettings(reloaded);
            setBaseUrlInput(reloaded.base_url);
            setModelInput(reloaded.model);
          }
        } catch {
          // Reload failure still preserves the mismatch error display below
        }
        if (isMountedRef.current) {
          setAskError(message);
        }
        return;
      }
      setAskError(message);
    } finally {
      if (conversationGenerationRef.current === requestGeneration) {
        setAsking(false);
      }
    }
  };

  const handleAskSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    await submitPrompt(prompt, true);
  };

  const handleRecordExchange = useCallback(
    (exchange: AgentExchange) => {
      onRecordAdvice(formatAgentResponseForHistory(exchange.prompt, exchange.response));
      setExchanges((current) =>
        current.map((item) =>
          item.id === exchange.id ? { ...item, recorded: true } : item,
        ),
      );
    },
    [onRecordAdvice],
  );

  const handleApplyTransform = useCallback(
    (transformId: string, label: string) => {
      onSelectTransform(transformId);
      setAppliedTransformNotice(`変換パネルで「${label}」を選択しました。`);
    },
    [onSelectTransform],
  );

  return (
    <section style={cardStyle} aria-labelledby="ctf-agent-heading">
      <div style={headerRowStyle}>
        <div>
          <h3 id="ctf-agent-heading" style={sectionHeadingStyle}>
            AI Assistant (CTF Agent)
          </h3>
          <p style={mutedStyle}>
            Workspace メモ・解析対象テキスト・検出候補・操作履歴をもとに、変換候補や次の調査手順、flag候補の解釈を日本語で提案します。
          </p>
        </div>
        <button
          type="button"
          onClick={() => setSettingsOpen((open) => !open)}
          style={secondaryButtonStyle}
        >
          {settingsOpen ? "API設定を閉じる" : "API設定を開く"}
        </button>
      </div>

      <div style={statusBarStyle}>
        <span>
          Endpoint: <code>{settings.base_url}</code>
        </span>
        <span>
          Model: <code>{settings.model}</code>
        </span>
        <span>
          API Key:{" "}
          <strong style={{ color: settings.has_api_key ? "var(--accent)" : "var(--warning)" }}>
            {settings.has_api_key
              ? `設定済み (${settings.api_key_hint ?? "****"})`
              : "未設定"}
          </strong>
        </span>
        <span>保存先: {formatStorageBackendLabel(settings.storage_backend)}</span>
      </div>

      {settingsOpen && (
        <form onSubmit={handleSaveSettings} style={settingsBoxStyle}>
          <h4 style={subHeadingStyle}>LLM API 設定 (OpenAI 互換)</h4>
          <label style={labelStyle} htmlFor="ctf-agent-base-url">
            Provider Endpoint (Base URL)
          </label>
          <input
            id="ctf-agent-base-url"
            value={baseUrlInput}
            onChange={(event) => setBaseUrlInput(event.target.value)}
            placeholder="https://api.openai.com/v1 または http://localhost:11434/v1"
            style={inputStyle}
          />

          <label style={labelStyle} htmlFor="ctf-agent-model">
            Model
          </label>
          <input
            id="ctf-agent-model"
            value={modelInput}
            onChange={(event) => setModelInput(event.target.value)}
            placeholder="gpt-4o-mini"
            style={inputStyle}
          />

          <label style={labelStyle} htmlFor="ctf-agent-api-key">
            API Key
          </label>
          <input
            id="ctf-agent-api-key"
            type="password"
            autoComplete="off"
            value={apiKeyInput}
            onChange={(event) => setApiKeyInput(event.target.value)}
            placeholder={
              settings.has_api_key
                ? "設定済み（更新する場合のみ新しいAPIキーを入力）"
                : "sk-...（ローカルLLMの場合は空欄可）"
            }
            style={inputStyle}
          />
          <p style={helperTextStyle}>
            APIキーは OS Keyring への保存を優先します。OS Keyring が利用できない環境ではディスクへ書き出さず起動中のメモリ上のみに一時保持するため、再起動後に再入力が必要です。生値は画面やログへ出力しません。
          </p>

          <div style={buttonRowStyle}>
            <button type="submit" disabled={savingSettings} style={buttonStyle}>
              {savingSettings ? "保存中..." : "設定を保存"}
            </button>
            <button
              type="button"
              disabled={savingSettings || !settings.has_api_key}
              onClick={handleDeleteApiKey}
              style={secondaryButtonStyle}
            >
              APIキーを削除
            </button>
            <button
              type="button"
              disabled={savingSettings}
              onClick={handleResetSettings}
              style={dangerButtonStyle}
            >
              設定を初期化
            </button>
          </div>
          {settingsMessage && <p style={accentMessageStyle}>{settingsMessage}</p>}
          {settingsError && <p style={errorStyle}>{settingsError}</p>}
        </form>
      )}

      <div style={contextSummaryStyle}>
        送信コンテキスト: Challenge「{workspace.challengeName || "Untitled Challenge"}」 / 入力{" "}
        {inputText.length} 文字 / 検出候補 {candidateCount} 件 / 操作履歴{" "}
        {workspace.operations.length} 件
      </div>
      <div
        style={isLocalEndpoint ? localNoticeStyle : remoteWarningStyle}
        role="note"
      >
        {isLocalEndpoint
          ? `ローカルエンドポイント (${settings.base_url}) へ送信します。`
          : `外部プロバイダー (${settings.base_url}) へ送信します: 「AIに相談」を実行すると、Workspaceメモ・入力テキスト・変換結果・検出候補・操作履歴が外部サーバーへ送信されます。機密情報を含めないようご注意ください。`}
      </div>

      <div style={quickPromptRowStyle}>
        {AGENT_QUICK_PROMPTS.map((item) => (
          <button
            key={item.id}
            type="button"
            disabled={asking}
            onClick={() => submitPrompt(item.prompt, false)}
            style={chipButtonStyle}
          >
            {item.label}
          </button>
        ))}
      </div>

      <form onSubmit={handleAskSubmit} style={{ display: "grid", gap: "10px" }}>
        <label style={labelStyle} htmlFor="ctf-agent-prompt">
          AIへの相談内容
        </label>
        <textarea
          id="ctf-agent-prompt"
          value={prompt}
          onChange={(event) => setPrompt(event.target.value)}
          placeholder="例: この文字列のエンコード方式と次に試すべき変換を教えて"
          rows={3}
          style={textareaStyle}
        />
        <div style={buttonRowStyle}>
          <button type="submit" disabled={asking} style={buttonStyle}>
            {asking ? "分析中..." : "AIに相談"}
          </button>
          {exchanges.length > 0 && (
            <button
              type="button"
              disabled={asking}
              onClick={invalidateConversation}
              style={secondaryButtonStyle}
            >
              会話をクリア
            </button>
          )}
        </div>
      </form>

      <p style={safetyNoteStyle}>
        ※ AIは分析・変換候補の提案・次の調査手順・flag解釈・記録支援のみを行います。ネットワーク攻撃やARP Spoof等の自動実行は行いません。
      </p>

      {askError && <p style={errorStyle}>{askError}</p>}
      {appliedTransformNotice && <p style={accentMessageStyle}>{appliedTransformNotice}</p>}

      {exchanges.length > 0 && (
        <div style={{ display: "grid", gap: "12px", marginTop: "14px" }}>
          {exchanges.map((exchange) => (
            <AgentExchangeCard
              key={exchange.id}
              exchange={exchange}
              onApplyTransform={handleApplyTransform}
              onRecordExchange={handleRecordExchange}
            />
          ))}
        </div>
      )}
    </section>
  );
};

const cardStyle: React.CSSProperties = {
  backgroundColor: "var(--bg-secondary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  padding: "16px",
};

const headerRowStyle: React.CSSProperties = {
  display: "flex",
  justifyContent: "space-between",
  alignItems: "flex-start",
  gap: "12px",
  flexWrap: "wrap",
  marginBottom: "12px",
};

const sectionHeadingStyle: React.CSSProperties = {
  color: "var(--accent)",
  fontSize: "14px",
  marginBottom: "6px",
};

const subHeadingStyle: React.CSSProperties = {
  color: "var(--accent)",
  fontSize: "13px",
  marginBottom: "10px",
};

const mutedStyle: React.CSSProperties = {
  color: "var(--text-secondary)",
  fontSize: "12px",
};

const statusBarStyle: React.CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  gap: "12px",
  padding: "10px 12px",
  backgroundColor: "var(--bg-primary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  fontSize: "12px",
  color: "var(--text-secondary)",
  marginBottom: "12px",
};

const settingsBoxStyle: React.CSSProperties = {
  backgroundColor: "var(--bg-primary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  padding: "14px",
  marginBottom: "14px",
};

const contextSummaryStyle: React.CSSProperties = {
  fontSize: "12px",
  color: "var(--text-secondary)",
  marginBottom: "8px",
};

const remoteWarningStyle: React.CSSProperties = {
  fontSize: "11px",
  color: "var(--warning)",
  backgroundColor: "var(--bg-primary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  padding: "8px 10px",
  marginBottom: "10px",
  lineHeight: 1.45,
};

const localNoticeStyle: React.CSSProperties = {
  fontSize: "11px",
  color: "var(--text-secondary)",
  marginBottom: "10px",
};

const quickPromptRowStyle: React.CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  gap: "8px",
  marginBottom: "12px",
};

const labelStyle: React.CSSProperties = {
  display: "block",
  fontSize: "12px",
  color: "var(--text-secondary)",
  marginBottom: "6px",
};

const inputStyle: React.CSSProperties = {
  width: "100%",
  boxSizing: "border-box",
  backgroundColor: "var(--bg-secondary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  color: "var(--text-primary)",
  fontFamily: "inherit",
  fontSize: "13px",
  marginBottom: "10px",
  padding: "8px",
};

const textareaStyle: React.CSSProperties = {
  ...inputStyle,
  backgroundColor: "var(--bg-primary)",
  marginBottom: 0,
  resize: "vertical",
};

const helperTextStyle: React.CSSProperties = {
  color: "var(--text-secondary)",
  fontSize: "11px",
  marginBottom: "10px",
};

const safetyNoteStyle: React.CSSProperties = {
  color: "var(--text-secondary)",
  fontSize: "11px",
  marginTop: "10px",
};

const buttonRowStyle: React.CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  alignItems: "center",
  gap: "10px",
};

const buttonStyle: React.CSSProperties = {
  padding: "8px 18px",
  backgroundColor: "var(--accent)",
  border: "none",
  borderRadius: "var(--radius)",
  color: "#000",
  fontSize: "13px",
  fontWeight: 600,
  cursor: "pointer",
  fontFamily: "inherit",
};

const secondaryButtonStyle: React.CSSProperties = {
  ...buttonStyle,
  backgroundColor: "var(--bg-tertiary)",
  border: "1px solid var(--border)",
  color: "var(--text-primary)",
};

const dangerButtonStyle: React.CSSProperties = {
  ...buttonStyle,
  backgroundColor: "var(--danger)",
  color: "#fff",
};

const chipButtonStyle: React.CSSProperties = {
  padding: "6px 12px",
  backgroundColor: "var(--bg-tertiary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  color: "var(--text-primary)",
  fontSize: "12px",
  cursor: "pointer",
  fontFamily: "inherit",
};

const smallActionButtonStyle: React.CSSProperties = {
  padding: "5px 10px",
  backgroundColor: "var(--accent)",
  border: "none",
  borderRadius: "var(--radius)",
  color: "#000",
  fontSize: "11px",
  fontWeight: 600,
  cursor: "pointer",
  fontFamily: "inherit",
  flexShrink: 0,
};

const accentMessageStyle: React.CSSProperties = {
  color: "var(--accent)",
  fontSize: "12px",
  marginTop: "8px",
};

const errorStyle: React.CSSProperties = {
  color: "var(--danger)",
  fontSize: "12px",
  marginTop: "8px",
};

const responseCardStyle: React.CSSProperties = {
  backgroundColor: "var(--bg-primary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  padding: "14px",
  display: "grid",
  gap: "10px",
};

const exchangeHeaderStyle: React.CSSProperties = {
  display: "flex",
  justifyContent: "space-between",
  alignItems: "center",
  gap: "12px",
  flexWrap: "wrap",
  borderBottom: "1px solid var(--border)",
  paddingBottom: "8px",
};

const responseSectionStyle: React.CSSProperties = {
  display: "grid",
  gap: "6px",
};

const responseLabelStyle: React.CSSProperties = {
  color: "var(--accent)",
  fontSize: "12px",
  fontWeight: 600,
};

const responseBodyStyle: React.CSSProperties = {
  fontSize: "13px",
  color: "var(--text-primary)",
  whiteSpace: "pre-wrap",
  lineHeight: 1.5,
};

const structuredListStyle: React.CSSProperties = {
  listStyle: "none",
  display: "grid",
  gap: "6px",
  margin: 0,
  padding: 0,
};

const structuredItemStyle: React.CSSProperties = {
  backgroundColor: "var(--bg-secondary)",
  border: "1px solid var(--border)",
  borderRadius: "var(--radius)",
  padding: "8px 10px",
  fontSize: "12px",
};

const transformRowStyle: React.CSSProperties = {
  display: "flex",
  justifyContent: "space-between",
  alignItems: "center",
  gap: "10px",
};

const itemDetailStyle: React.CSSProperties = {
  color: "var(--text-secondary)",
  fontSize: "12px",
  marginTop: "4px",
  whiteSpace: "pre-wrap",
};

const orderedListStyle: React.CSSProperties = {
  paddingLeft: "20px",
  fontSize: "12px",
  color: "var(--text-primary)",
};

const codeInlineStyle: React.CSSProperties = {
  color: "var(--accent)",
  fontSize: "12px",
  wordBreak: "break-all",
};
