import type { ReactNode } from "react";
import { Input } from "@proxyshard/shardx-ui-kit";
import { ProxyFolderSelect, type ProxyEntry, type TnbExtractRequest } from "../../../entities/proxy";
import { useT } from "../../../shared/i18n";
import { SelectField } from "../../../shared/ui/SelectField";
import { ExtractRouteField } from "./ExtractRouteField";

const protocols = [
  { value: "socks5", label: "SOCKS5" },
  { value: "http", label: "HTTP" },
  { value: "https", label: "HTTPS" },
] satisfies { value: ProxyEntry["kind"]; label: string }[];

export function ProviderFormFields({
  name, namePlaceholder, folder, protocol, locationFields, sessionFields, disabled,
  extractRoute, extractFirstHopProxyId, onExtractRouteChange, onExtractFirstHopProxyIdChange,
  onNameChange, onFolderChange, onProtocolChange,
}: {
  name: string;
  namePlaceholder?: string;
  folder: string;
  protocol: ProxyEntry["kind"];
  locationFields: ReactNode;
  sessionFields: ReactNode;
  disabled: boolean;
  onNameChange: (value: string) => void;
  onFolderChange: (value: string) => void;
  onProtocolChange: (value: ProxyEntry["kind"]) => void;
  extractRoute?: TnbExtractRequest["route"];
  extractFirstHopProxyId?: string;
  onExtractRouteChange?: (route: TnbExtractRequest["route"]) => void;
  onExtractFirstHopProxyIdChange?: (proxyId: string) => void;
}) {
  const t = useT();
  return (
    <div className="@container/provider flex min-w-0 flex-col gap-3" data-provider-form-grid>
      <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[460px]/provider:grid-cols-2">
        <Input inputSize="xsmall" wrapperClassName="gap-[6px]" label={t("provider.name")}
          value={name} placeholder={namePlaceholder ?? t("provider.namePlaceholder")} disabled={disabled}
          onChange={(event) => onNameChange(event.target.value)} />
        <ProxyFolderSelect value={folder} onChange={onFolderChange} disabled={disabled} />
      </div>
      {locationFields}
      {sessionFields}
      <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[460px]/provider:grid-cols-3">
        <SelectField label={t("tnb.protocol")} value={protocol} options={protocols}
          disabled={disabled} onChange={onProtocolChange} />
        {onExtractRouteChange && (
          <ExtractRouteField
            layout="fields"
            route={extractRoute ?? "system"}
            firstHopProxyId={extractFirstHopProxyId ?? ""}
            disabled={disabled}
            onRouteChange={onExtractRouteChange}
            onFirstHopProxyIdChange={onExtractFirstHopProxyIdChange ?? (() => {})}
          />
        )}
      </div>
    </div>
  );
}
