import type {
  CtfAgentCandidateGroup,
  CtfAgentContext,
  CtfAgentMessage,
  CtfAgentResponse,
  SuggestedTransform,
} from "../../types";
import type { CtfTransform, CtfWorkspace } from "./types";

export const MAX_AGENT_HISTORY_EXCHANGES = 8;
export const MAX_DISPLAYED_AGENT_EXCHANGES = 20;
export const AGENT_ENDPOINT_MISMATCH_PREFIX = "Agent error: [ENDPOINT_MISMATCH]";

export const isEndpointMismatchError = (message: string): boolean =>
  message.startsWith(AGENT_ENDPOINT_MISMATCH_PREFIX);

export const isLocalAgentEndpoint = (baseUrl: string): boolean => {
  try {
    const parsed = new URL(baseUrl.trim());
    const host = parsed.hostname.toLowerCase();
    return host === "localhost" || host === "127.0.0.1" || host === "::1" || host === "[::1]";
  } catch {
    return false;
  }
};

export interface AgentQuickPrompt {
  readonly id: string;
  readonly label: string;
  readonly prompt: string;
}

export const AGENT_QUICK_PROMPTS: readonly AgentQuickPrompt[] = [
  {
    id: "suggest-transforms",
    label: "変換候補を提案",
    prompt:
      "現在の入力テキストと自動解析結果から、次に試すべき変換候補を優先度順に提案してください。",
  },
  {
    id: "next-steps",
    label: "次の調査手順を提案",
    prompt:
      "ワークスペースのメモとこれまでの操作履歴を踏まえて、次に確認すべき調査手順を提案してください。",
  },
  {
    id: "interpret-flags",
    label: "flag候補を解釈",
    prompt:
      "検出されたflag候補や出力文字列の妥当性・意味を解釈し、追加で確認すべき点を教えてください。",
  },
] as const;

export interface BuildCtfAgentContextParams {
  workspace: CtfWorkspace;
  inputText: string;
  detectedCandidates: CtfAgentCandidateGroup[];
  latestTransformName?: string | null;
  latestTransformOutput?: string | null;
  availableTransforms: readonly CtfTransform[];
}

export const buildCtfAgentContext = ({
  workspace,
  inputText,
  detectedCandidates,
  latestTransformName = null,
  latestTransformOutput = null,
  availableTransforms,
}: BuildCtfAgentContextParams): CtfAgentContext => ({
  challenge_name: workspace.challengeName,
  category: workspace.category ?? null,
  notes: workspace.notes,
  input_text: inputText,
  latest_transform_name: latestTransformName,
  latest_transform_output: latestTransformOutput,
  detected_candidates: detectedCandidates
    .filter((group) => group.values.length > 0)
    .map((group) => ({
      kind: group.kind,
      values: group.values.slice(0, 10),
    })),
  recent_operations: workspace.operations.slice(0, 10).map((operation) => ({
    name: operation.name,
    status: operation.status,
    input_summary: operation.inputSummary,
    output_summary: operation.outputSummary,
    notes: operation.notes,
  })),
  available_transforms: availableTransforms.map((transform) => ({
    id: transform.id,
    label: transform.label,
    category: transform.category,
    description: transform.description,
  })),
});

export const findMatchingTransformId = (
  suggestion: SuggestedTransform,
  availableTransforms: readonly CtfTransform[],
): string | null => {
  if (suggestion.transform_id) {
    const byId = availableTransforms.find(
      (transform) => transform.id === suggestion.transform_id,
    );
    if (byId) return byId.id;
  }

  const normalizedLabel = suggestion.label.trim().toLowerCase();
  if (!normalizedLabel) return null;

  const byLabel = availableTransforms.find(
    (transform) =>
      transform.label.toLowerCase() === normalizedLabel ||
      transform.id.toLowerCase() === normalizedLabel,
  );
  return byLabel ? byLabel.id : null;
};

export const formatStorageBackendLabel = (backend: string): string => {
  switch (backend) {
    case "os-keyring":
      return "OS Keyring";
    case "session-memory":
      return "メモリ一時保持（再起動後に再入力が必要）";
    case "none":
      return "未保存";
    default:
      return backend;
  }
};

export const buildAgentConversationHistory = (
  exchangesNewestFirst: readonly { prompt: string; response: CtfAgentResponse }[],
): CtfAgentMessage[] =>
  [...exchangesNewestFirst.slice(0, MAX_AGENT_HISTORY_EXCHANGES)]
    .reverse()
    .flatMap((exchange) => [
      { role: "user" as const, content: exchange.prompt },
      {
        role: "assistant" as const,
        content: formatAgentResponseForConversationHistory(exchange.response),
      },
    ]);

export const formatAgentResponseForConversationHistory = (
  response: CtfAgentResponse,
): string => {
  const parts: string[] = [response.summary];
  if (response.suggested_transforms.length > 0) {
    parts.push(
      `変換候補:\n${response.suggested_transforms
        .map((item) => `- ${item.label}${item.reason ? `: ${item.reason}` : ""}`)
        .join("\n")}`,
    );
  }
  if (response.next_steps.length > 0) {
    parts.push(
      `次の調査手順:\n${response.next_steps
        .map((step, index) => `${index + 1}. ${step}`)
        .join("\n")}`,
    );
  }
  if (response.flag_interpretations.length > 0) {
    parts.push(
      `flag候補の解釈:\n${response.flag_interpretations
        .map((item) => `- ${item.candidate}: ${item.assessment}`)
        .join("\n")}`,
    );
  }
  return parts.join("\n\n");
};

export const formatAgentResponseForHistory = (
  prompt: string,
  response: CtfAgentResponse,
): {
  name: string;
  inputSummary: string;
  outputSummary: string;
  notes: string;
} => {
  const noteParts: string[] = [];
  if (response.suggested_transforms.length > 0) {
    noteParts.push(
      `変換候補: ${response.suggested_transforms.map((item) => item.label).join(", ")}`,
    );
  }
  if (response.next_steps.length > 0) {
    noteParts.push(`次手順: ${response.next_steps.join(" / ")}`);
  }
  if (response.flag_interpretations.length > 0) {
    noteParts.push(
      `flag候補解釈: ${response.flag_interpretations
        .map((item) => `${item.candidate}: ${item.assessment}`)
        .join(" / ")}`,
    );
  }
  if (response.notes_for_writeup) {
    noteParts.push(response.notes_for_writeup);
  }

  return {
    name: `AI Assistant (${response.model})`,
    inputSummary: prompt.trim(),
    outputSummary: response.summary,
    notes: noteParts.join("\n"),
  };
};
