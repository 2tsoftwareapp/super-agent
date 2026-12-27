import { useEffect, useMemo, useState } from "react";
import { Trash2, X } from "lucide-react";
import { rpc as invoke } from "../lib/daemon";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { useKeyStatus, useVendorConfigs, storeKey, deleteKey, refreshKeyStatus } from "../lib/providerKeys";
import { useAppToast } from "../lib/toast";

interface EmbeddingSettings {
  provider_id: string | null;
  model: string | null;
}

export function ProviderSetup({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) {
  const keyStatus = useKeyStatus();
  const vendors = useVendorConfigs();
  const toast = useAppToast();

  const [vendorId, setVendorId] = useState<string>("anthropic");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [embeddingProviderId, setEmbeddingProviderId] = useState<string | null>(null);
  const [embeddingModel, setEmbeddingModel] = useState("");
  const [embeddingBusy, setEmbeddingBusy] = useState(false);

  const vendor = vendors.find((v) => v.id === vendorId) ?? vendors[0] ?? null;
  const [baseUrl, setBaseUrl] = useState("");
  const [testing, setTesting] = useState(false);
  const [test, setTest] = useState<{ ok: boolean; latency_ms: number; models: string[]; detail: string } | null>(null);

  useEffect(() => {
    setBaseUrl(vendor?.base_url ?? "");
    setTest(null);
  }, [vendor?.id, vendor?.base_url]);

  const runTest = async () => {
    if (!vendor) return;
    setTesting(true);
    setTest(null);
    try {
      setTest(await invoke("test_provider_connection", { providerId: vendor.id, baseUrl: vendor.keyless ? baseUrl : null }));
    } catch (error) {
      setTest({ ok: false, latency_ms: 0, models: [], detail: String(error) });
    } finally {
      setTesting(false);
    }
  };

  const saveEndpoint = async () => {
    if (!vendor) return;
    try {
      await invoke("save_provider_endpoint", { providerId: vendor.id, baseUrl });
      await refreshKeyStatus();
      toast.success(`${vendor.display} endpoint saved`, "provider active");
    } catch (error) {
      toast.error("Couldn't save endpoint", String(error));
    }
  };
  const configuredVendors = vendors.filter((v) => keyStatus[v.id]);

  useEffect(() => {
    if (!isOpen) return;
    invoke<EmbeddingSettings>("get_embedding_settings")
      .then((settings) => {
        setEmbeddingProviderId(settings.provider_id);
        setEmbeddingModel(settings.model ?? "");
      })
      .catch((error) => toast.error("Couldn't load embedding settings", String(error)));
  }, [isOpen, toast]);

  const vendorOptions = useMemo<SelectOption[]>(
    () =>
      vendors.map((v) => ({
        value: v.id,
        label: v.display,
        sub: keyStatus[v.id] ? "configured" : v.env,
        dot: keyStatus[v.id] ? "ok" : "muted",
      })),
    [vendors, keyStatus],
  );

  const embeddingOptions = useMemo<SelectOption[]>(() => {
    const items: SelectOption[] = [{ value: "", label: "Automatic", sub: "First configured embedding provider" }];
    for (const v of vendors) {
      if (v.kind === "openai_compat" && (keyStatus[v.id] || v.id === embeddingProviderId)) {
        items.push({ value: v.id, label: v.display, sub: v.env });
      }
    }
    return items;
  }, [vendors, keyStatus, embeddingProviderId]);

  const saveEmbedding = async (providerId: string | null = embeddingProviderId, model: string = embeddingModel) => {
    if (embeddingBusy) return;
    setEmbeddingBusy(true);
    try {
      const saved = await invoke<EmbeddingSettings>("save_embedding_settings", {
        providerId,
        model: model.trim() || null,
      });
      setEmbeddingProviderId(saved.provider_id);
      setEmbeddingModel(saved.model ?? "");
      toast.success(
        "Embedding settings saved",
        providerId || model.trim() ? "embedding override active" : "automatic embedding selection restored",
      );
    } catch (error) {
      toast.error("Couldn't save embedding settings", String(error));
    } finally {
      setEmbeddingBusy(false);
    }
  };

  const save = async () => {
    const trimmed = key.trim();
    if (!vendor || !trimmed || busy) return;
    setBusy(true);
    try {
      await storeKey(vendor.id, trimmed);
      setKey("");
      toast.success(`${vendor.display} key stored`, "provider active");
    } catch (error) {
      toast.error("Couldn't store key", String(error));
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: string, display: string) => {
    try {
      await deleteKey(id);
      toast.success(`${display} key removed`);
    } catch (error) {
      toast.error("Couldn't remove key", String(error));
    }
  };

  if (!isOpen) return null;

  return (
    <div
      className="sa-modal-mask"
      role="dialog"
      aria-modal="true"
      aria-label="Connect a provider"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="sa-modal-dialog" style={{ width: 667 }}>
        <div className="sa-subnav-head" style={{ padding: "0 16px" }}>
          <span className="sa-subnav-head-title">Connect a provider</span>
          <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={onClose} aria-label="Close">
            <X size={16} />
          </button>
        </div>

        <div style={{ padding: 18, overflowY: "auto", display: "flex", flexDirection: "column", gap: 18 }}>
          <div className="sa-setting-desc">
            Keys stay local in your OS keyring, or in <code className="sa-mono">~/.config/super-agent/credentials.json</code> when none is available.
          </div>

          <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
            <CustomSelect
              ariaLabel="Provider"
              value={vendor?.id ?? vendorId}
              options={vendorOptions}
              onChange={setVendorId}
            />
            {vendor?.keyless ? (
              <>
                <input
                  className="sa-kb-input sa-mono"
                  aria-label="Base URL"
                  value={baseUrl}
                  onChange={(e) => {
                    setBaseUrl(e.target.value);
                    setTest(null);
                  }}
                />
                <button type="button" className="sa-btn-primary sa-btn-field" onClick={() => void saveEndpoint()}>
                  Save
                </button>
              </>
            ) : (
              <>
                <input
                  className="sa-kb-input"
                  aria-label="API key"
                  type="password"
                  value={key}
                  onChange={(e) => setKey(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void save();
                  }}
                  placeholder={vendor ? vendor.placeholder || "paste key…" : "select a provider"}
                />
                <button
                  type="button"
                  className="sa-btn-primary sa-btn-field"
                  disabled={!vendor || !key.trim() || busy}
                  onClick={() => void save()}
                >
                  {busy ? "Saving..." : "Save"}
                </button>
              </>
            )}
            <button type="button" className="sa-btn-secondary sa-btn-field" disabled={!vendor || testing} onClick={() => void runTest()}>
              {testing ? "Testing…" : "Test connection"}
            </button>
          </div>

          {test && (
            <div className="sa-setting-desc" role="status">
              <span className={`sa-chip${test.ok ? " ok" : ""}`}>{test.ok ? "reachable" : "failed"}</span>{" "}
              {test.detail} {test.ok && `· ${test.latency_ms}ms`}
              {test.models.length > 0 && (
                <div className="sa-mono" style={{ maxHeight: 96, overflowY: "auto" }}>{test.models.join(", ")}</div>
              )}
            </div>
          )}

          {vendor && (
            <div className="sa-setting-desc">
              {vendor.keyless ? "Start the server first, then test and save:" : "Key portal:"} <code className="sa-mono">{vendor.source}</code> · env fallback:{" "}
              <code className="sa-mono">{vendor.env}</code>
            </div>
          )}

          <div className="sa-settings-group">
            <div className="sa-doc-h2">Embeddings for code search</div>
            <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
              <CustomSelect
                ariaLabel="Embedding provider override"
                value={embeddingProviderId ?? ""}
                options={embeddingOptions}
                onChange={(v) => setEmbeddingProviderId(v || null)}
              />
              <input
                className="sa-kb-input sa-mono"
                aria-label="Embedding model override"
                value={embeddingModel}
                onChange={(e) => setEmbeddingModel(e.target.value)}
                placeholder="text-embedding-3-small"
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                className="sa-btn-ghost sa-btn-sm"
                disabled={embeddingBusy || (!embeddingProviderId && !embeddingModel)}
                onClick={() => {
                  setEmbeddingProviderId(null);
                  setEmbeddingModel("");
                  void saveEmbedding(null, "");
                }}
              >
                Automatic
              </button>
              <button
                type="button"
                className="sa-btn-secondary sa-btn-sm"
                disabled={embeddingBusy}
                onClick={() => void saveEmbedding()}
              >
                Save embeddings
              </button>
            </div>
            <div className="sa-setting-desc">
              Environment variables <code className="sa-mono">SUPER_AGENT_EMBEDDING_PROVIDER</code> and{" "}
              <code className="sa-mono">SUPER_AGENT_EMBEDDING_MODEL</code> take precedence when set.
            </div>
          </div>

          {configuredVendors.length > 0 && (
            <div className="sa-settings-surface">
              {configuredVendors.map((v) => (
                <div key={v.id} className="sa-setting-row">
                  <span className="sa-setting-name">
                    <span className="sa-dot ok" />
                    <span>{v.display}</span>
                    <span className="sa-chip ok">configured</span>
                  </span>
                  <button
                    type="button"
                    className="sa-btn-ghost sa-btn-sm"
                    aria-label={`Remove ${v.display} key`}
                    onClick={() => void remove(v.id, v.display)}
                  >
                    <Trash2 size={16} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="sa-review-dock">
          <span className="sa-subnav-sub">{configuredVendors.length} provider(s) configured</span>
          <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={onClose}>
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
