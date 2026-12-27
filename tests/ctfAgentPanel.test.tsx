import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import React from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createCtfWorkspace } from "../src/features/ctf/history";

const mockInvoke = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => mockInvoke(...args),
}));

const { CtfAgentPanel } = await import("../src/components/ctf/CtfAgentPanel");

describe("CtfAgentPanel", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  afterEach(() => {
    cleanup();
  });

  it("設定の取得・保存・APIキー削除・初期化を適切なTauriコマンドで呼ぶこと", async () => {
    mockInvoke
      .mockResolvedValueOnce({
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: true,
        api_key_hint: "sk-...9876",
        storage_backend: "os-keyring",
      })
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockResolvedValueOnce({
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      });

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Demo CTF")}
        inputText="ZmxhZ3tkZW1vfQ=="
        detectedCandidates={[{ kind: "Base64らしい文字列", values: ["ZmxhZ3tkZW1vfQ=="] }]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={vi.fn()}
        onRecordAdvice={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("get_agent_settings");
    });

    fireEvent.change(screen.getByLabelText("Provider Endpoint (Base URL)"), {
      target: { value: "http://localhost:11434/v1" },
    });
    fireEvent.change(screen.getByLabelText("Model"), {
      target: { value: "llama3.1" },
    });
    fireEvent.change(screen.getByLabelText("API Key"), {
      target: { value: "sk-test-secret-9876" },
    });

    fireEvent.click(screen.getByRole("button", { name: "設定を保存" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("save_agent_settings", {
        baseUrl: "http://localhost:11434/v1",
        model: "llama3.1",
        apiKey: "sk-test-secret-9876",
      });
    });

    expect(await screen.findByText(/設定済み \(sk-\.\.\.9876\)/)).toBeTruthy();
    expect((screen.getByLabelText("API Key") as HTMLInputElement).value).toBe("");

    fireEvent.click(screen.getByRole("button", { name: "APIキーを削除" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("delete_agent_api_key");
    });

    fireEvent.click(screen.getByRole("button", { name: "設定を初期化" }));
    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("reset_agent_settings");
    });
  });

  it("CTFコンテキスト付きでask_ctf_agentを呼び、変換選択と操作履歴記録ができること", async () => {
    const onSelectTransform = vi.fn();
    const onRecordAdvice = vi.fn();

    mockInvoke
      .mockResolvedValueOnce({
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        has_api_key: true,
        api_key_hint: "sk-...abcd",
        storage_backend: "session-memory",
      })
      .mockResolvedValueOnce({
        model: "gpt-4o-mini",
        summary: "Base64デコードを試すとflag候補が得られる可能性が高いです。",
        suggested_transforms: [
          {
            transform_id: "base64-decode",
            label: "Base64 Decode",
            reason: "末尾に==パディングがあるため",
          },
        ],
        next_steps: ["変換パネルでBase64 Decodeを実行する"],
        flag_interpretations: [
          {
            candidate: "flag{demo}",
            assessment: "標準的なflag形式に一致します。",
          },
        ],
        notes_for_writeup: "Base64デコードでflagを抽出",
        raw_reply: "{}",
      });

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Base64 Challenge")}
        inputText="ZmxhZ3tkZW1vfQ=="
        detectedCandidates={[{ kind: "Base64らしい文字列", values: ["ZmxhZ3tkZW1vfQ=="] }]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={onSelectTransform}
        onRecordAdvice={onRecordAdvice}
      />,
    );

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("get_agent_settings");
    });

    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "この入力の解き方を教えて" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "ask_ctf_agent",
        expect.objectContaining({
          request: expect.objectContaining({
            prompt: "この入力の解き方を教えて",
            context: expect.objectContaining({
              challenge_name: "Base64 Challenge",
              input_text: "ZmxhZ3tkZW1vfQ==",
            }),
          }),
        }),
      );
    });

    expect(
      await screen.findByText("Base64デコードを試すとflag候補が得られる可能性が高いです。"),
    ).toBeTruthy();
    expect(screen.getByText("変換パネルでBase64 Decodeを実行する")).toBeTruthy();
    expect(screen.getByText("flag{demo}")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "この変換を選択" }));
    expect(onSelectTransform).toHaveBeenCalledWith("base64-decode");

    fireEvent.click(screen.getByRole("button", { name: "操作履歴に記録" }));
    expect(onRecordAdvice).toHaveBeenCalledWith(
      expect.objectContaining({
        name: "AI Assistant (gpt-4o-mini)",
        inputSummary: "この入力の解き方を教えて",
      }),
    );
    expect(screen.getByRole("button", { name: "操作履歴に記録済み" })).toBeTruthy();
  });

  it("クイック相談は下書きを消さず、追質問の会話履歴を時系列かつ構造情報付きで送り、接続先変更時に履歴をクリアすること", async () => {
    mockInvoke
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockResolvedValueOnce({
        model: "llama3.1",
        summary: "初回要約",
        suggested_transforms: [],
        next_steps: ["手順A", "手順B"],
        flag_interpretations: [],
        notes_for_writeup: "",
        raw_reply: "{}",
      })
      .mockResolvedValueOnce({
        model: "llama3.1",
        summary: "2回目要約",
        suggested_transforms: [],
        next_steps: [],
        flag_interpretations: [],
        notes_for_writeup: "",
        raw_reply: "{}",
      })
      .mockResolvedValueOnce({
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        has_api_key: true,
        api_key_hint: "sk-...1234",
        storage_backend: "os-keyring",
      });

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Followup CTF")}
        inputText="test"
        detectedCandidates={[]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={vi.fn()}
        onRecordAdvice={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("get_agent_settings");
    });

    // Write a draft and click quick prompt -> draft must remain
    const promptBox = screen.getByLabelText("AIへの相談内容") as HTMLTextAreaElement;
    fireEvent.change(promptBox, { target: { value: "未送信の下書き" } });
    fireEvent.click(screen.getByRole("button", { name: "変換候補を提案" }));

    expect(await screen.findByText("初回要約")).toBeTruthy();
    expect(promptBox.value).toBe("未送信の下書き");

    // Submit follow-up -> history must include step list in chronological order
    fireEvent.change(promptBox, { target: { value: "手順2を詳しく" } });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenLastCalledWith(
        "ask_ctf_agent",
        expect.objectContaining({
          request: expect.objectContaining({
            prompt: "手順2を詳しく",
            history: [
              expect.objectContaining({ role: "user" }),
              expect.objectContaining({
                role: "assistant",
                content: expect.stringContaining("2. 手順B"),
              }),
            ],
          }),
        }),
      );
    });

    // Switching endpoint clears previous conversation history
    fireEvent.change(screen.getByLabelText("Provider Endpoint (Base URL)"), {
      target: { value: "https://api.openai.com/v1" },
    });
    fireEvent.change(screen.getByLabelText("Model"), {
      target: { value: "gpt-4o-mini" },
    });
    fireEvent.change(screen.getByLabelText("API Key"), {
      target: { value: "sk-new-key-1234" },
    });
    fireEvent.click(screen.getByRole("button", { name: "設定を保存" }));

    await waitFor(() => {
      expect(screen.queryByText("初回要約")).toBeNull();
    });
  });

  it("接続先変更中に保留中だったAI応答が後から会話へ混入しないことと、リモート送信警告が表示されること", async () => {
    let resolvePendingAsk!: (value: unknown) => void;
    const pendingAsk = new Promise((resolve) => {
      resolvePendingAsk = resolve;
    });

    mockInvoke
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockImplementationOnce(() => pendingAsk)
      .mockResolvedValueOnce({
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        has_api_key: true,
        api_key_hint: "sk-...9999",
        storage_backend: "session-memory",
      });

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Race CTF")}
        inputText="secret-input"
        detectedCandidates={[]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={vi.fn()}
        onRecordAdvice={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(/ローカルエンドポイント/)).toBeTruthy();
    });

    // Start an ask request on localhost
    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "ローカルへの質問" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("ask_ctf_agent", expect.anything());
    });

    // While ask is still pending, switch endpoint to remote OpenAI
    fireEvent.change(screen.getByLabelText("Provider Endpoint (Base URL)"), {
      target: { value: "https://api.openai.com/v1" },
    });
    fireEvent.change(screen.getByLabelText("Model"), {
      target: { value: "gpt-4o-mini" },
    });
    fireEvent.change(screen.getByLabelText("API Key"), {
      target: { value: "sk-remote-key-9999" },
    });
    fireEvent.click(screen.getByRole("button", { name: "設定を保存" }));

    // Remote data-transmission warning must now be visible
    expect(await screen.findByText(/外部プロバイダー .* へ送信します/)).toBeTruthy();

    // Now the stale localhost response arrives -> must be discarded!
    resolvePendingAsk({
      model: "llama3.1",
      summary: "遅延して届いた旧プロバイダーの回答",
      suggested_transforms: [],
      next_steps: [],
      flag_interpretations: [],
      notes_for_writeup: "",
      raw_reply: "{}",
    });

    // Wait a tick and confirm stale response was never added
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByText("遅延して届いた旧プロバイダーの回答")).toBeNull();
  });

  it("expected_base_url不一致エラー時に設定を再読込し会話をクリアしてエラー表示すること", async () => {
    mockInvoke
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockResolvedValueOnce({
        model: "llama3.1",
        summary: "ローカルでの初回回答",
        suggested_transforms: [],
        next_steps: [],
        flag_interpretations: [],
        notes_for_writeup: "",
        raw_reply: "{}",
      })
      .mockRejectedValueOnce(
        "Agent error: [ENDPOINT_MISMATCH] 表示中の接続先が最新の保存設定と一致しません。設定を再読み込みして接続先を確認してから再送信してください。",
      )
      .mockResolvedValueOnce({
        base_url: "https://api.openai.com/v1",
        model: "gpt-4o-mini",
        has_api_key: true,
        api_key_hint: "sk-...5678",
        storage_backend: "os-keyring",
      });

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Multi-Instance CTF")}
        inputText="sample"
        detectedCandidates={[]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={vi.fn()}
        onRecordAdvice={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(screen.getByText(/ローカルエンドポイント/)).toBeTruthy();
    });

    // First ask succeeds on localhost
    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "初回質問" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));
    expect(await screen.findByText("ローカルでの初回回答")).toBeTruthy();

    // Second ask hits ENDPOINT_MISMATCH because another instance changed endpoint to OpenAI
    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "別インスタンス変更後の質問" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith(
        "ask_ctf_agent",
        expect.objectContaining({
          request: expect.objectContaining({
            expected_base_url: "http://localhost:11434/v1",
          }),
        }),
      );
    });

    // Settings reloaded -> remote warning shown, previous conversation cleared, error visible
    expect(await screen.findByText(/外部プロバイダー .* へ送信します/)).toBeTruthy();
    expect(screen.queryByText("ローカルでの初回回答")).toBeNull();
    expect(screen.getByText(/ENDPOINT_MISMATCH/)).toBeTruthy();
  });

  it("プロバイダーエラー本文にENDPOINT_MISMATCH文字列が含まれても会話履歴を消去しないこと", async () => {
    mockInvoke
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockResolvedValueOnce({
        model: "llama3.1",
        summary: "保持されるべき初回回答",
        suggested_transforms: [],
        next_steps: [],
        flag_interpretations: [],
        notes_for_writeup: "",
        raw_reply: "{}",
      })
      .mockRejectedValueOnce(
        "Agent error: LLM API リクエストが失敗しました (HTTP 400): [ENDPOINT_MISMATCH] upstream error text",
      );

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Provider Error CTF")}
        inputText="sample"
        detectedCandidates={[]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={vi.fn()}
        onRecordAdvice={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("get_agent_settings");
    });

    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "初回質問" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));
    expect(await screen.findByText("保持されるべき初回回答")).toBeTruthy();

    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "2回目質問" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    expect(await screen.findByText(/upstream error text/)).toBeTruthy();
    // Conversation history must remain intact and settings must not be reloaded
    expect(screen.getByText("保持されるべき初回回答")).toBeTruthy();
    expect(mockInvoke).toHaveBeenCalledTimes(3);
  });

  it("送信後にtextareaへ追記した下書きが応答完了時に消えないこと", async () => {
    let resolvePendingAsk!: (value: unknown) => void;
    const pendingAsk = new Promise((resolve) => {
      resolvePendingAsk = resolve;
    });

    mockInvoke
      .mockResolvedValueOnce({
        base_url: "http://localhost:11434/v1",
        model: "llama3.1",
        has_api_key: false,
        api_key_hint: null,
        storage_backend: "none",
      })
      .mockImplementationOnce(() => pendingAsk);

    render(
      <CtfAgentPanel
        workspace={createCtfWorkspace("Draft Preservation CTF")}
        inputText="sample"
        detectedCandidates={[]}
        latestTransformName={null}
        latestTransformOutput={null}
        onSelectTransform={vi.fn()}
        onRecordAdvice={vi.fn()}
      />,
    );

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("get_agent_settings");
    });

    const promptBox = screen.getByLabelText("AIへの相談内容") as HTMLTextAreaElement;
    fireEvent.change(promptBox, { target: { value: "最初の質問" } });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    await waitFor(() => {
      expect(mockInvoke).toHaveBeenCalledWith("ask_ctf_agent", expect.anything());
    });

    // User edits/appends to the textarea while the request is in-flight
    fireEvent.change(promptBox, { target: { value: "最初の質問 + 追記中の次の質問" } });

    resolvePendingAsk({
      model: "llama3.1",
      summary: "応答完了",
      suggested_transforms: [],
      next_steps: [],
      flag_interpretations: [],
      notes_for_writeup: "",
      raw_reply: "{}",
    });

    expect(await screen.findByText("応答完了")).toBeTruthy();
    expect(promptBox.value).toBe("最初の質問 + 追記中の次の質問");
  });

  it("React.StrictMode下でもENDPOINT_MISMATCH後に設定再読込とエラー表示が復旧すること", async () => {
    const initialSettings = {
      base_url: "http://localhost:11434/v1",
      model: "llama3.1",
      has_api_key: false,
      api_key_hint: null,
      storage_backend: "none",
    };
    const updatedSettings = {
      base_url: "https://api.openai.com/v1",
      model: "gpt-4o-mini",
      has_api_key: true,
      api_key_hint: "sk-...4321",
      storage_backend: "os-keyring",
    };
    let mismatchTriggered = false;
    mockInvoke.mockImplementation(async (command: string) => {
      if (command === "get_agent_settings") {
        return mismatchTriggered ? updatedSettings : initialSettings;
      }
      if (command === "ask_ctf_agent") {
        mismatchTriggered = true;
        throw "Agent error: [ENDPOINT_MISMATCH] 表示中の接続先が最新の保存設定と一致しません。";
      }
      throw new Error(`unexpected command: ${command}`);
    });

    render(
      <React.StrictMode>
        <CtfAgentPanel
          workspace={createCtfWorkspace("StrictMode CTF")}
          inputText="sample"
          detectedCandidates={[]}
          latestTransformName={null}
          latestTransformOutput={null}
          onSelectTransform={vi.fn()}
          onRecordAdvice={vi.fn()}
        />
      </React.StrictMode>,
    );

    await waitFor(() => {
      expect(screen.getByText(/ローカルエンドポイント/)).toBeTruthy();
    });

    fireEvent.change(screen.getByLabelText("AIへの相談内容"), {
      target: { value: "StrictModeテスト" },
    });
    fireEvent.click(screen.getByRole("button", { name: "AIに相談" }));

    expect(await screen.findByText(/外部プロバイダー .* へ送信します/)).toBeTruthy();
    expect(screen.getByText(/ENDPOINT_MISMATCH/)).toBeTruthy();
  });
});
