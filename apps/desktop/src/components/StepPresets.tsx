import { useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { STEPS } from "../lib/steps";
import { useKeyStatus, useVendorConfigs, vendorDisplay } from "../lib/providerKeys";
import { formatModelRefs, parseModelRefs } from "../lib/modelRefs";
import { CustomSelect } from "./CustomSelect";
import type { AgentsConfig, StepPreset } from "../types";

const ROWS = [...STEPS.map((s) => ({ id: s.id as string, label: s.label })), { id: "chat", label: "Chat" }];

export function StepPresets({ config, onSave }: { config: AgentsConfig; onSave: (next: AgentsConfig, message: string) => void }) {
  const keyStatus = useKeyStatus();
  const vendors = useVendorConfigs();
  const [models, setModels] = useState<Record<string, string[]>>({});

  const loadModels = (providerId: string) => {
    if (!providerId || models[providerId]) return;
    invoke<{ id: string }[]>("list_models", { providerId })
      .then((list) => setModels((current) => ({ ...current, [providerId]: list.map((m) => m.id) })))
      .catch(() => undefined);
  };

  const save = (step: string, preset: StepPreset) => {
    const steps = { ...config.steps };
    if (preset.provider_id || preset.fallbacks.length > 0) steps[step] = preset;
    else delete steps[step];
    onSave({ ...config, steps }, `Saved the ${step} preset`);
  };

  return (
    <section className="sa-settings-group">
      <div className="sa-settings-group-head">
        <h2 className="sa-doc-h2">Step model presets</h2>
        <span className="sa-subnav-sub">Built-in agent only</span>
      </div>
      <p className="sa-setting-desc">
        Steps left on “Workspace default” use the composer’s model. Fallbacks are tried in order on rate limits, server
        and network errors, written as <code className="sa-mono">provider:model</code>, comma separated.
      </p>
      <div className="sa-settings-surface">
        {ROWS.map(({ id, label }) => {
          const preset = config.steps?.[id] ?? { fallbacks: [] };
          const providerId = preset.provider_id ?? "";
          const options = [
            { value: "", label: "Workspace default" },
            ...vendors
              .filter((v) => keyStatus[v.id] || v.id === providerId)
              .map((v) => ({ value: v.id, label: vendorDisplay(v.id) })),
          ];
          return (
            <div key={id} className="sa-setting-row" style={{ flexWrap: "wrap", gap: 8 }}>
              <span className="sa-setting-name" style={{ minWidth: 100 }}>{label}</span>
              <CustomSelect
                ariaLabel={`Provider for ${label}`}
                value={providerId}
                options={options}
                onChange={(value) => {
                  loadModels(value);
                  save(id, { ...preset, provider_id: value || null, model: null });
                }}
              />
              {providerId && (
                <>
                  <input
                    key={`${providerId}:${preset.model ?? ""}`}
                    className="sa-kb-input sa-mono"
                    aria-label={`Model for ${label}`}
                    placeholder="model id (required)"
                    list={`models-${providerId}`}
                    defaultValue={preset.model ?? ""}
                    onFocus={() => loadModels(providerId)}
                    onBlur={(e) => {
                      const model = e.target.value.trim();
                      if (model !== (preset.model ?? "")) save(id, { ...preset, model: model || null });
                    }}
                  />
                  <datalist id={`models-${providerId}`}>
                    {(models[providerId] ?? []).map((m) => <option key={m} value={m} />)}
                  </datalist>
                </>
              )}
              <input
                key={formatModelRefs(preset.fallbacks)}
                className="sa-kb-input sa-mono"
                aria-label={`Fallbacks for ${label}`}
                placeholder="Fallbacks, e.g. openai:gpt-5"
                defaultValue={formatModelRefs(preset.fallbacks)}
                onBlur={(e) => {
                  const fallbacks = parseModelRefs(e.target.value);
                  if (formatModelRefs(fallbacks) !== formatModelRefs(preset.fallbacks)) save(id, { ...preset, fallbacks });
                }}
              />
            </div>
          );
        })}
      </div>
    </section>
  );
}
