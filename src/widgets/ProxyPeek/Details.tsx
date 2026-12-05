import { useEffect, useMemo, useState, type ReactNode } from "react";
import { IconButton } from "@proxyshard/shardx-ui-kit";
import { EyeIcon, EyeOffIcon } from "../../shared/icons";
import { CountryFlag } from "../../shared/ui/CountryFlag";
import { SelectField } from "../../shared/ui/SelectField";
import { PropertyRow, PropertySheet, PropertyValue } from "../../shared/ui/peek";
import { toast } from "../../shared/model/toast";
import { useT } from "../../shared/i18n";
import type { ProxyEntry } from "../../entities/proxy";
import { readHy2Options } from "../../entities/proxy";
import { PS_SIGNATURES, psActive, psSignatureSet } from "../../entities/proxyshard";

const KIND = { socks5: "SOCKS5", http: "HTTP", https: "HTTPS", hy2: "HY2" } as const;

/// A proxy's details, read: label and value rows, as the profile panel's.
/// Nothing here changes the proxy; Edit in the header opens the dialog where
/// it is changed and saved by hand. The password is dots until the eye shows
/// it (and then it is on the screen, not just in the page).
export function Details({ proxy: p }: { proxy: ProxyEntry }) {
  const t = useT();
  const [shown, setShown] = useState(false);
  const none = t("proxyPeek.none");
  const capability = p.kind === "hy2"
    ? t("provider.hy2Capability")
    : p.kind === "https" ? t("provider.httpsCapability") : p.kind === "http" ? t("provider.httpCapability") : t("provider.socksCapability");
  const hy2 = p.kind === "hy2" ? readHy2Options(p.provider_options) : null;
  const row = (id: string, label: string, value: ReactNode, opts: { empty?: boolean; wrap?: boolean; mono?: boolean; selectable?: boolean } = {}) => (
    <PropertyRow id={id} label={label}>
      {() => (
        <PropertyValue empty={opts.empty} wrap={opts.wrap}>
          <span {...(opts.selectable ? { "data-selectable": "" } : {})} className={opts.mono ? "mono min-w-0 truncate" : opts.wrap ? "min-w-0 whitespace-pre-wrap break-words" : "min-w-0 truncate"}>{value}</span>
        </PropertyValue>
      )}
    </PropertyRow>
  );
  return (
    <PropertySheet>
      {/* 2 px between 32 px rows, as the profile panel's. */}
      <div className="flex flex-col gap-[2px]">
        {row("provider", t("tnb.source"), p.provider_id || t("tnb.custom"))}
        {row("capabilities", t("provider.capabilities"), capability, { wrap: true })}
        {row("unverified", t("provider.unverified"), t("provider.unverifiedHelp"), { wrap: true })}
        {row("type", t("proxyEditor.typeLabel"), KIND[p.kind])}
        {row("chain-policy", t("proxyChain.policyLabel"), t(
          p.proxy_chain_policy === "enabled" ? "proxyChain.policyEnabled"
            : p.proxy_chain_policy === "disabled" ? "proxyChain.policyDisabled"
              : p.proxy_chain_policy === "prefer_first_hop" ? "proxyChain.policyPreferFirstHop"
              : !p.proxy_chain_policy || p.proxy_chain_policy === "inherit" ? "proxyChain.policyInherit"
                : "proxyChain.errorPolicy"
        ), { wrap: true })}
        {row("host", t("proxyEditor.hostLabel"), p.host, { mono: true, selectable: true })}
        {row("port", t("proxyEditor.portLabel"), p.port, { mono: true, selectable: true })}
        {hy2 && hy2.sni && row("hy2-sni", t("hy2.sniLabel"), hy2.sni, { mono: true, selectable: true })}
        {hy2 && row("hy2-insecure", t("hy2.insecureLabel"), hy2.insecure ? t("hy2.insecureEnabled") : t("hy2.insecureDisabled"))}
        {hy2 && hy2.obfs && row("hy2-obfs", t("hy2.obfsLabel"), hy2.obfs)}
        {hy2 && hy2.pinSha256 && row("hy2-pin", t("hy2.certSha256Label"), hy2.pinSha256, { mono: true, selectable: true })}
        {row("username", t("proxyEditor.usernameLabel"), p.username || none, { empty: !p.username, selectable: !!p.username })}
        <PropertyRow id="password" label={t("proxyEditor.passwordLabel")}>
          {() => (
            <>
              <PropertyValue empty={!p.password}>
                {!p.password ? <span className="truncate">{none}</span>
                  : shown ? <span data-selectable className="mono min-w-0 truncate">{p.password}</span>
                  : <span aria-hidden="true" className="min-w-0 truncate">••••••••</span>}
              </PropertyValue>
              {p.password && (
                // One name, "Show password"; whether it is shown is `aria-pressed` (PC-073).
                <IconButton
                  size="3xsmall"
                  label={t("proxyPeek.showPassword")}
                  aria-pressed={shown}
                  icon={shown ? <EyeOffIcon className="size-3.5" /> : <EyeIcon className="size-3.5" />}
                  onClick={() => setShown((v) => !v)}
                />
              )}
            </>
          )}
        </PropertyRow>
        <PropertyRow id="country" label={t("proxyEditor.countryLabel")}>
          {() => (
            <PropertyValue empty={!p.country}>
              {p.country ? (
                <>
                  <CountryFlag cc={p.country} height={14} />
                  <span className="truncate">{p.country}</span>
                </>
              ) : <span className="truncate">{none}</span>}
            </PropertyValue>
          )}
        </PropertyRow>
        {row("notes", t("proxyPeek.notes"), p.notes || t("peek.noNotes"), { empty: !p.notes, wrap: true, selectable: !!p.notes })}
      </div>
      <p data-chain-choice-note className="m-0 text-help text-text-sub-600">{t("proxyChain.policyHelp")}</p>
      <Signature proxy={p} />
    </PropertySheet>
  );
}

/// A proxy from a ProxyShard DC/ISP order (its notes carry the order id) can
/// change the p0f OS signature of its IP. It applies at once, as a command
/// does: it changes the order at ProxyShard, not this proxy's saved fields.
function Signature({ proxy }: { proxy: ProxyEntry }) {
  const t = useT();
  const orderId = useMemo(() => {
    const m = proxy.notes.match(/ProxyShard (?:order|订单) (\d+)/);
    return m ? Number(m[1]) : null;
  }, [proxy.notes]);
  const [current, setCurrent] = useState("");
  useEffect(() => {
    if (!orderId) return;
    let alive = true;
    psActive(orderId)
      .then((r) => { if (alive) setCurrent((r.data ?? []).find((d: { ip: string }) => d.ip === proxy.host)?.signature ?? ""); })
      .catch(() => {});
    return () => { alive = false; };
  }, [orderId, proxy.host]);
  if (!orderId) return null;
  return (
    <div className="mt-stack-md">
      <SelectField
        label={t("proxyEditor.signatureLabel", { n: orderId })}
        value={current}
        placeholder={t("proxyEditor.signatureKeep")}
        options={PS_SIGNATURES}
        onChange={(sig) => {
          if (!sig || sig === current) return;
          psSignatureSet(orderId, [{ ip: proxy.host, signature: sig }])
            .then(() => { setCurrent(sig); toast.ok(t("proxyEditor.p0fSet", { sig })); })
            .catch((e) => toast.fail({ title: t("proxyEditor.p0fFailed"), detail: e }));
        }}
      />
    </div>
  );
}
