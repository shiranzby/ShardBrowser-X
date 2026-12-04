import type { ReactNode } from "react";
import { Input, Switch } from "@proxyshard/shardx-ui-kit";
import { ProxyFolderSelect, type ProxyEntry } from "../../../entities/proxy";
import { useT } from "../../../shared/i18n";
import { FieldGroup } from "../../../shared/ui/FieldGroup";
import { SelectField } from "../../../shared/ui/SelectField";
import { ProviderWebsiteLink } from "./ProviderEndpointFields";

const protocols = [
  { value: "socks5", label: "SOCKS5" },
  { value: "http", label: "HTTP" },
  { value: "https", label: "HTTPS" },
] satisfies { value: ProxyEntry["kind"]; label: string }[];

export function ProviderFormFields({
  name, namePlaceholder, website, folder, protocol, locationFields, sessionFields, disabled,
  useSystemProxy, onUseSystemProxyChange, onNameChange, onWebsiteChange, onFolderChange, onProtocolChange,
}: {
  name: string;
  namePlaceholder?: string;
  website: string;
  folder: string;
  protocol: ProxyEntry["kind"];
  locationFields: ReactNode;
  sessionFields: ReactNode;
  disabled: boolean;
  onNameChange: (value: string) => void;
  onWebsiteChange?: (value: string) => void;
  onFolderChange: (value: string) => void;
  onProtocolChange: (value: ProxyEntry["kind"]) => void;
  useSystemProxy?: boolean;
  onUseSystemProxyChange?: (value: boolean) => void;
}) {
  const t = useT();
  return (
    <div className="@container/provider flex min-w-0 flex-col gap-3" data-provider-form-grid>
      <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[460px]/provider:grid-cols-3">
        <Input inputSize="xsmall" wrapperClassName="gap-[6px]" label={t("provider.name")}
          value={name} placeholder={namePlaceholder ?? t("provider.namePlaceholder")} disabled={disabled}
          onChange={(event) => onNameChange(event.target.value)} />
        {onWebsiteChange
          ? <Input inputSize="xsmall" wrapperClassName="gap-[6px]" label={t("provider.website")} value={website} technical
              disabled={disabled}
              rightAddon={/^https?:\/\//i.test(website)
                ? <ProviderWebsiteLink url={website} label={t("provider.visitWebsite")} /> : undefined}
              onChange={(event) => onWebsiteChange(event.target.value)} />
          : <FieldGroup label={t("provider.website")}>
              {(labelId) => <div aria-labelledby={labelId} className="flex min-h-[30px] min-w-0 items-center">
                <ProviderWebsiteLink url={website} />
              </div>}
            </FieldGroup>}
        <ProxyFolderSelect value={folder} onChange={onFolderChange} disabled={disabled} />
      </div>
      {locationFields}
      {sessionFields}
      <div className="grid min-w-0 grid-cols-1 items-end gap-3 @min-[460px]/provider:grid-cols-3">
        <SelectField label={t("tnb.protocol")} value={protocol} options={protocols}
          disabled={disabled} onChange={onProtocolChange} />
        {onUseSystemProxyChange && <div className="flex min-h-[30px] items-center @min-[460px]/provider:col-span-2">
          <Switch
            label={t("provider.useSystemProxy")}
            checked={useSystemProxy ?? true}
            disabled={disabled}
            onChange={onUseSystemProxyChange}
          />
        </div>}
      </div>
    </div>
  );
}
