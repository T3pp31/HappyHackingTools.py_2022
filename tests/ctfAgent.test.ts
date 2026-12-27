import { describe, expect, it } from "vitest";
import {
  buildAgentConversationHistory,
  buildCtfAgentContext,
  findMatchingTransformId,
  formatAgentResponseForConversationHistory,
  formatAgentResponseForHistory,
  formatStorageBackendLabel,
  isLocalAgentEndpoint,
  MAX_AGENT_HISTORY_EXCHANGES,
} from "../src/features/ctf/agent";
import {
  appendCtfOperation,
  createCtfOperation,
  createCtfWorkspace,
  updateCtfWorkspaceNotes,
} from "../src/features/ctf/history";
import { CTF_TRANSFORMS } from "../src/features/ctf/transforms";
import type { CtfAgentResponse } from "../src/types";

describe("CTF Agent helpers", () => {
  it("buildCtfAgentContext はワークスペース・入力・検出候補・操作履歴を整形する", () => {
    let workspace = createCtfWorkspace("Crypto 101");
    workspace = updateCtfWorkspaceNotes(workspace, "Base64っぽい文字列が配布された");
    workspace = appendCtfOperation(
      workspace,
      createCtfOperation({
        name: "Base64 Decode",
        inputSummary: "ZmxhZ3tkZW1vfQ==",
        outputSummary: "flag{demo}",
        status: "success",
        notes: "デコード成功",
      }),
    );

    const context = buildCtfAgentContext({
      workspace,
      inputText: "ZmxhZ3tkZW1vfQ==",
      detectedCandidates: [
        { kind: "flag形式候補", values: [] },
        { kind: "Base64らしい文字列", values: ["ZmxhZ3tkZW1vfQ=="] },
      ],
      latestTransformName: "Base64 Decode",
      latestTransformOutput: "flag{demo}",
      availableTransforms: CTF_TRANSFORMS,
    });

    expect(context.challenge_name).toBe("Crypto 101");
    expect(context.notes).toBe("Base64っぽい文字列が配布された");
    expect(context.input_text).toBe("ZmxhZ3tkZW1vfQ==");
    expect(context.detected_candidates).toEqual([
      { kind: "Base64らしい文字列", values: ["ZmxhZ3tkZW1vfQ=="] },
    ]);
    expect(context.recent_operations).toHaveLength(1);
    expect(context.recent_operations[0].name).toBe("Base64 Decode");
    expect(context.available_transforms.length).toBe(CTF_TRANSFORMS.length);
  });

  it("findMatchingTransformId は transform_id または label からアプリ内変換を特定する", () => {
    expect(
      findMatchingTransformId(
        { transform_id: "base64-decode", label: "Base64 Decode", reason: "test" },
        CTF_TRANSFORMS,
      ),
    ).toBe("base64-decode");

    expect(
      findMatchingTransformId(
        { transform_id: null, label: "base64 decode", reason: "test" },
        CTF_TRANSFORMS,
      ),
    ).toBe("base64-decode");

    expect(
      findMatchingTransformId(
        { transform_id: "unknown-id", label: "Unknown Transform", reason: "test" },
        CTF_TRANSFORMS,
      ),
    ).toBeNull();
  });

  it("formatStorageBackendLabel は保存バックエンド名を日本語ラベルへ変換する", () => {
    expect(formatStorageBackendLabel("os-keyring")).toBe("OS Keyring");
    expect(formatStorageBackendLabel("session-memory")).toBe(
      "メモリ一時保持（再起動後に再入力が必要）",
    );
    expect(formatStorageBackendLabel("none")).toBe("未保存");
  });

  it("isLocalAgentEndpoint はループバックとリモートURLを正しく判定する", () => {
    expect(isLocalAgentEndpoint("http://localhost:11434/v1")).toBe(true);
    expect(isLocalAgentEndpoint("http://127.0.0.1:8000/v1")).toBe(true);
    expect(isLocalAgentEndpoint("http://[::1]:11434/v1")).toBe(true);
    expect(isLocalAgentEndpoint("https://api.openai.com/v1")).toBe(false);
    expect(isLocalAgentEndpoint("not-a-url")).toBe(false);
  });

  it("buildAgentConversationHistory は直近8往復分を時系列順で返す", () => {
    const baseResponse: CtfAgentResponse = {
      model: "gpt-4o-mini",
      summary: "summary",
      suggested_transforms: [],
      next_steps: [],
      flag_interpretations: [],
      notes_for_writeup: "",
      raw_reply: "{}",
    };
    // newest-first: q10, q9, ..., q1
    const exchanges = Array.from({ length: 10 }, (_, idx) => ({
      prompt: `q${10 - idx}`,
      response: { ...baseResponse, summary: `a${10 - idx}` },
    }));

    const history = buildAgentConversationHistory(exchanges);
    expect(history).toHaveLength(MAX_AGENT_HISTORY_EXCHANGES * 2);
    expect(history[0]).toEqual({ role: "user", content: "q3" });
    expect(history[1]).toEqual({ role: "assistant", content: "a3" });
    expect(history[history.length - 2]).toEqual({ role: "user", content: "q10" });
    expect(history[history.length - 1]).toEqual({ role: "assistant", content: "a10" });
  });

  it("formatAgentResponseForHistory はAI回答を操作履歴用エントリに整形する", () => {
    const response: CtfAgentResponse = {
      model: "gpt-4o-mini",
      summary: "Base64デコードが有効です。",
      suggested_transforms: [
        { transform_id: "base64-decode", label: "Base64 Decode", reason: "パディング一致" },
      ],
      next_steps: ["デコード後にflag形式を確認"],
      flag_interpretations: [
        { candidate: "flag{demo}", assessment: "標準的なflag形式に一致" },
      ],
      notes_for_writeup: "Base64で解決",
      raw_reply: "{}",
    };

    const entry = formatAgentResponseForHistory("次に何をする？", response);
    expect(entry.name).toBe("AI Assistant (gpt-4o-mini)");
    expect(entry.inputSummary).toBe("次に何をする？");
    expect(entry.outputSummary).toBe("Base64デコードが有効です。");
    expect(entry.notes).toContain("変換候補: Base64 Decode");
    expect(entry.notes).toContain("次手順: デコード後にflag形式を確認");
    expect(entry.notes).toContain("flag候補解釈: flag{demo}: 標準的なflag形式に一致");
    expect(entry.notes).toContain("Base64で解決");

    const historyText = formatAgentResponseForConversationHistory(response);
    expect(historyText).toContain("Base64デコードが有効です。");
    expect(historyText).toContain("1. デコード後にflag形式を確認");
    expect(historyText).toContain("flag{demo}: 標準的なflag形式に一致");
  });
});
