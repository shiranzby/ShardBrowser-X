import { Button, SegmentControl } from "@proxyshard/shardx-ui-kit";
import type { ProviderDefaults } from "../../../entities/proxy";
import { useT } from "../../../shared/i18n";
import { FieldGroup } from "../../../shared/ui/FieldGroup";

export type ProviderMethod = NonNullable<ProviderDefaults["connection_method"]>;
type Provider = "tnbproxy" | "1024proxy" | "custom";
export const allProviderMethods = ["account", "api"] as const;

export function customGatewayAvailable(defaults: ProviderDefaults): boolean {
  try {
    const gateway = new URL(defaults.custom_server.trim());
    return gateway.protocol === `${defaults.custom_kind}:`
      && Boolean(gateway.hostname && (gateway.port || gateway.protocol !== "socks5:"))
      && gateway.port !== "0"
      && (gateway.pathname === "" || gateway.pathname === "/")
      && !gateway.username && !gateway.password && !gateway.search && !gateway.hash;
  } catch {
    return false;
  }
}

export function providerMethods(defaults: ProviderDefaults | null, provider: Provider): readonly ProviderMethod[] {
  if (provider !== "custom" || !defaults) return allProviderMethods;
  const hasGateway = customGatewayAvailable(defaults);
  const hasApi = defaults.custom_extract_url_saved;
  return allProviderMethods.filter((method) => method === "account" ? hasGateway : hasApi);
}

export function providerMethod(defaults: ProviderDefaults | null, provider: Provider, methods = providerMethods(defaults, provider)): ProviderMethod {
  const preferred = defaults?.connection_method
    ?? (provider === "tnbproxy" || (provider === "custom" && defaults?.custom_extract_url_saved) ? "api" : "account");
  return methods.includes(preferred) ? preferred : (methods[0] ?? preferred);
}

export function ProviderMethodSelect({
  value, onChange, disabled, methods, onConfigure,
}: {
  value: ProviderMethod;
  onChange: (method: ProviderMethod) => void;
  disabled?: boolean;
  methods: readonly ProviderMethod[];
  onConfigure?: (method: ProviderMethod) => void;
}) {
  const t = useT();
  const labels = { account: t("provider.accountMethod"), api: t("provider.apiMethod") };
  const other = value === "api" ? "account" : "api";
  return (
    <FieldGroup label={t("provider.connectionMethod")}>
      {(labelId) => methods.length === 1
        ? <div className="flex min-h-[28px] flex-wrap items-center gap-2 text-secondary text-text-sub-600">
            <span>{labels[value]}</span>
            {onConfigure && <Button type="button" variant="neutral" mode="ghost" size="xsmall"
              disabled={disabled} onClick={() => onConfigure(other)}>{t("provider.configureMethod", { method: labels[other] })}</Button>}
          </div>
        : <SegmentControl
            aria-labelledby={labelId}
            size="xsmall"
            fit
            items={methods.map((method) => ({ value: method, label: labels[method], disabled }))}
            value={value}
            onChange={(method) => onChange(method === "api" ? "api" : "account")}
          />}
    </FieldGroup>
  );
}
