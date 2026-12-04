import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button, Combobox, Input, Popover, type ComboboxOption } from "@proxyshard/shardx-ui-kit";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ChevronDownIcon } from "../../../shared/icons";
import { useT } from "../../../shared/i18n";
import { toast } from "../../../shared/model/toast";
import { FieldGroup } from "../../../shared/ui/FieldGroup";

const TNB_HOSTS = ["hkdata.adv.tnbproxy.com", "usdata.adv.tnbproxy.com"];
export const TNB_DEFAULT_GATEWAY = `${TNB_HOSTS[0]}:4104`;
export const TNB_DEFAULT_EXTRACT_SERVER = `http://${TNB_HOSTS[0]}:9090`;

export function providerWebsiteUrl(provider: "tnbproxy" | "1024proxy" | "custom", customWebsite = ""): string {
  if (provider === "tnbproxy") return "https://dash.tnbproxy.com";
  if (provider === "1024proxy") return "https://1024proxy.com/";
  return customWebsite.trim();
}

export function ProviderWebsiteLink({ url, label }: { url: string; label?: string }) {
  const t = useT();
  if (!/^https?:\/\//i.test(url)) return null;
  return <a href={url} className="inline-flex h-[28px] max-w-full items-center gap-1.5 rounded-control bg-bg-weak-50 px-2.5 text-secondary text-primary-text transition-hover hover:bg-bg-soft-200 truncate" onClick={(event) => {
    event.preventDefault();
    void openUrl(url).catch(() => toast.err(t("provider.openWebsiteFailed")));
  }}>{label ?? url.replace(/^https?:\/\//i, "")}</a>;
}

function providerGatewayParts(gateway: string): { host: string; port: string } {
  const address = gateway.replace(/^[a-z][\w+.-]*:\/\//i, "").replace(/\/$/, "");
  if (address.startsWith("[")) {
    const close = address.indexOf("]");
    if (close !== -1) return { host: address.slice(1, close), port: address.slice(close + 1).replace(/^:/, "") };
  }
  const separator = address.lastIndexOf(":");
  return separator !== -1 && address.indexOf(":") === separator
    ? { host: address.slice(0, separator), port: address.slice(separator + 1) }
    : { host: address, port: "" };
}

function gatewayAddress(host: string, port: string): string {
  if (!host && !port) return "";
  const address = host.includes(":") && !host.startsWith("[") ? `[${host}]` : host;
  return `${address}${port ? `:${port}` : ""}`;
}

const tnbHostOptions = TNB_HOSTS.map((host) => ({ value: host, label: host, hint: "4104" }));
const tnbExtractOptions = TNB_HOSTS.map((host) => ({ value: `http://${host}:9090`, label: `${host}:9090` }));

function EndpointSelect({ label, value, options, onChange, disabled }: {
  label: string;
  value: string;
  options: ComboboxOption[];
  onChange: (value: string) => void;
  disabled?: boolean;
}) {
  const t = useT();
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const choose = (next: string) => {
    onChange(next);
    setOpen(false);
    anchor.current?.focus();
  };
  return (
    <FieldGroup label={label}>
      {(labelId) => <>
        <Button ref={anchor} size="xsmall" variant="neutral" mode="stroke" className="w-full min-w-0"
          contentAlign="start" aria-labelledby={labelId} aria-haspopup="dialog" aria-expanded={open}
          rightIcon={<ChevronDownIcon className="size-3.5" />} disabled={disabled} onClick={() => setOpen(!open)}>
          {options.find((option) => option.value === value)?.label ?? (value || t("proxyFolder.select"))}
        </Button>
        <Popover open={open && !disabled} onOpenChange={setOpen} anchorRef={anchor} align="start"
          aria-label={label} className="w-[300px] max-w-[calc(var(--viewport-w)-2rem)] p-0">
          <Combobox aria-label={label} value={value} options={options} onChange={choose}
            onCreate={choose} createLabel={(name) => t("provider.useEndpoint", { name })} />
        </Popover>
      </>}
    </FieldGroup>
  );
}

function ProviderGatewayFields({ value, onChange, tnb, disabled }: {
  value: string;
  onChange?: (address: string) => void;
  tnb: boolean;
  disabled?: boolean;
}) {
  const t = useT();
  const { host, port } = providerGatewayParts(value);
  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,2fr)_minmax(0,1fr)] items-start gap-3">
      {tnb && onChange
        ? <EndpointSelect label={t("proxyEditor.hostLabel")} value={host} options={tnbHostOptions} disabled={disabled}
            onChange={(next) => onChange(gatewayAddress(next, TNB_HOSTS.includes(next) ? "4104" : port))} />
        : <Input inputSize="xsmall" wrapperClassName="gap-[6px]" label={t("proxyEditor.hostLabel")} value={host} disabled={disabled} readOnly={!onChange} technical
            onChange={(e) => onChange?.(gatewayAddress(e.target.value, port))} />}
      <Input inputSize="xsmall" wrapperClassName="gap-[6px]" label={t("proxyEditor.portLabel")} value={port} disabled={disabled}
        readOnly={!onChange} inputMode="numeric" onChange={(e) => onChange?.(gatewayAddress(host, e.target.value))} />
    </div>
  );
}

export type ProviderAdvancedInput = {
  value: string;
  onChange?: (value: string) => void;
  placeholder?: string;
  hint?: string;
  feedback?: ReactNode;
};

function AdvancedInput({ label, field, type = "text", disabled }: {
  label: string;
  field: ProviderAdvancedInput;
  type?: "text" | "password" | "url";
  disabled?: boolean;
}) {
  return <div className="flex min-w-0 flex-col gap-1.5">
    <Input label={label} type={type} inputSize="xsmall" wrapperClassName="gap-[6px]"
      value={field.value} placeholder={field.placeholder} hint={field.hint} disabled={disabled} readOnly={!field.onChange}
      technical={type === "url"} secret={type === "password"} autoComplete={type === "password" ? "new-password" : "off"}
      onChange={(event) => field.onChange?.(event.target.value)} />
    {field.feedback}
  </div>;
}

export function ProviderAdvancedOptions({ gateway, onGatewayChange, website, onWebsiteChange, provider, access, open, disabled, children }: {
  gateway: string;
  onGatewayChange?: (value: string) => void;
  website?: string;
  onWebsiteChange?: (value: string) => void;
  provider: "tnbproxy" | "1024proxy" | "custom";
  access: { method: "account"; username: ProviderAdvancedInput; password: ProviderAdvancedInput }
    | { method: "api"; server: ProviderAdvancedInput };
  open?: boolean;
  disabled?: boolean;
  children?: ReactNode;
}) {
  const t = useT();
  const [expanded, setExpanded] = useState(Boolean(open));
  useEffect(() => {
    if (open) setExpanded(true);
  }, [open]);
  return <details open={expanded} onToggle={(event) => setExpanded(event.currentTarget.open)}>
    <summary className="cursor-pointer py-1 text-secondary text-text-sub-600">{t("provider.advancedOptions")}</summary>
    <div className="@container/provider-options flex min-w-0 flex-col gap-3 pt-2">
      <ProviderGatewayFields value={gateway} onChange={onGatewayChange} tnb={provider === "tnbproxy"} disabled={disabled} />
      {access.method === "account" ? <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[360px]/provider-options:grid-cols-2">
        <AdvancedInput label={t("proxyEditor.usernameLabel")} field={access.username} disabled={disabled} />
        <AdvancedInput label={t("proxyEditor.passwordLabel")} field={access.password} type="password" disabled={disabled} />
      </div> : provider === "tnbproxy" ? <EndpointSelect label={t("tnb.server")} value={access.server.value}
        options={tnbExtractOptions} disabled={disabled}
        onChange={(value) => access.server.onChange?.(extractServerUrl(value))} />
        : <AdvancedInput label={t("tnb.server")} field={access.server} disabled={disabled} type="url" />}
      {onWebsiteChange && (
        <Input
          inputSize="xsmall"
          wrapperClassName="gap-[6px]"
          label={t("provider.website")}
          type="url"
          technical
          value={website ?? ""}
          placeholder="https://"
          disabled={disabled}
          onChange={(event) => onWebsiteChange(event.target.value)}
        />
      )}
      {children}
    </div>
  </details>;
}

export function extractServerUrl(value: string): string {
  const server = value.trim();
  return server && !server.includes("://") ? `http://${server}` : server;
}
