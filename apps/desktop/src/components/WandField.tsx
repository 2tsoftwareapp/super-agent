import { useState, type ReactNode } from "react";
import { Loader2, WandSparkles } from "lucide-react";
import { rpc } from "../lib/daemon";
import { useAppToast } from "../lib/toast";
import { DEFAULT_MODEL } from "../lib/modelIds";

export const WAND_AGENT_KEY = "super-agent-wand-agent";
export const WAND_FOLLOW_CHAT = "chat";

/**
 * Agent for suggestions: the one picked in Settings → ACP Agents ("Magic wand agent"), or by default
 * the agent/model currently selected in the chat composer.
 */
function currentAgentChoice() {
  const chatAgent = localStorage.getItem("super-agent-acp-agent") ?? "builtin";
  const pref = localStorage.getItem(WAND_AGENT_KEY) ?? WAND_FOLLOW_CHAT;
  const agentId = pref === WAND_FOLLOW_CHAT ? chatAgent : pref;
  let model = "";
  if (agentId === "builtin") {
    model = localStorage.getItem("super-agent-model") ?? DEFAULT_MODEL;
  } else {
    try {
      model = JSON.parse(localStorage.getItem("super-agent-acp-models") ?? "{}")[agentId] ?? "";
    } catch {
      /* agent default */
    }
  }
  return { agentId, model, providerId: localStorage.getItem("super-agent-provider") ?? "anthropic" };
}

/**
 * Wraps a text input/textarea with a "magic wand" that asks the selected ACP agent to draft or
 * improve the field's content. The result replaces the value via `onSuggest` (user can still edit).
 */
export function useSuggest({
  field,
  value,
  context = "",
  projectRoot,
  onSuggest,
}: {
  field: string;
  value: string;
  context?: string;
  projectRoot: string | null;
  onSuggest: (text: string) => void;
}) {
  const toast = useAppToast();
  const [busy, setBusy] = useState(false);

  async function run() {
    if (!projectRoot || busy) return;
    setBusy(true);
    try {
      const { agentId, model, providerId } = currentAgentChoice();
      const res = await rpc<{ text: string }>("suggest_text", {
        input: {
          project_root: projectRoot,
          field,
          current: value,
          context,
          provider_id: providerId,
          model,
          agent_id: agentId,
        },
      });
      onSuggest(res.text);
    } catch (e) {
      toast.error("Suggestion failed", String(e));
    } finally {
      setBusy(false);
    }
  }
  return { busy, run };
}

export function WandField({
  multiline = false,
  children,
  ...opts
}: {
  field: string;
  value: string;
  context?: string;
  projectRoot: string | null;
  onSuggest: (text: string) => void;
  children: ReactNode;
  multiline?: boolean;
}) {
  const { field, value, projectRoot } = opts;
  const { busy, run } = useSuggest(opts);

  return (
    <div className={`sa-wand-field${multiline ? " multiline" : ""}`}>
      {children}
      <button
        type="button"
        className="sa-wand-btn"
        disabled={!projectRoot || busy}
        aria-label={value.trim() ? `Improve ${field} with AI` : `Draft ${field} with AI`}
        title={value.trim() ? "Improve with AI" : "Draft with AI"}
        onClick={() => void run()}
      >
        {busy ? <Loader2 size={14} className="sa-spin" /> : <WandSparkles size={14} />}
      </button>
    </div>
  );
}
