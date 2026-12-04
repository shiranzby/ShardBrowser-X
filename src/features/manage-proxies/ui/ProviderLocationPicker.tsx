import { useId, useMemo, useRef, useState } from "react";
import { Button, Combobox, Label, Popover, type ComboboxOption } from "@proxyshard/shardx-ui-kit";
import { ChevronDownIcon } from "../../../shared/icons";
import { useLang, useT } from "../../../shared/i18n";
import type { TnbLocation, TnbLocationsRequest } from "../../../entities/proxy";

/** A location option keeps its source code when selected or entered manually. */
export type ProviderLocationState = {
  status: "idle" | "loading" | "ready" | "error" | "unavailable";
  items: TnbLocation[];
  errorCode?: string;
};
type LocationLevel = "country" | "region" | "city";

const countryNames = {
  en: new Intl.DisplayNames(["en"], { type: "region", fallback: "none" }),
  zh: new Intl.DisplayNames(["zh"], { type: "region", fallback: "none" }),
  ru: new Intl.DisplayNames(["ru"], { type: "region", fallback: "none" }),
};

function manualLocationCode(query: string, level: LocationLevel): string | null {
  const value = query.trim();
  if (level === "country") {
    const code = value.toUpperCase();
    return /^[A-Z]{2}$/.test(code) && countryNames.en.of(code) ? code : null;
  }
  return /^[\p{L}\p{N}][\p{L}\p{N} ._'’-]{0,79}$/u.test(value) ? value : null;
}

function names(item: TnbLocation, level: LocationLevel) {
  const code = item.code.toUpperCase();
  if (level !== "country" || !/^[A-Z]{2}$/.test(code)) return {};
  return { en: countryNames.en.of(code), zh: countryNames.zh.of(code), ru: countryNames.ru.of(code) };
}

export function ProviderLocationPicker({ level, value, state, route = "direct", disabled, onLoad, onChange }: {
  level: LocationLevel;
  value: TnbLocation | null;
  state: ProviderLocationState;
  route?: TnbLocationsRequest["route"];
  disabled: boolean;
  onLoad?: () => void;
  onChange: (value: TnbLocation | null) => void;
}) {
  const t = useT();
  const lang = useLang((s) => s.lang);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const labelId = useId();
  const anchor = useRef<HTMLButtonElement>(null);
  const label = level === "country" ? t("provider.country") : level === "region" ? t("tnbGeo.region") : t("tnbGeo.city");
  const any = level === "country" ? t("tnbGeo.anyCountry") : level === "region" ? t("tnbGeo.anyRegion") : t("tnbGeo.anyCity");
  const searchLabel = level === "country" ? t("tnbGeo.searchCountry") : level === "region" ? t("tnbGeo.searchRegion") : t("tnbGeo.searchCity");
  const display = (item: TnbLocation) => {
    const translated = names(item, level);
    return translated[lang] || item.label;
  };
  const options = useMemo<ComboboxOption[]>(() => [
    { value: "0", label: any, keywords: ["0", "all", "any", "不限", "global"] },
    ...state.items.filter((item) => item.code !== "0").map((item) => {
      const translated = names(item, level);
      const label = translated[lang] || item.label;
      return { value: item.code, label, hint: item.code === label ? undefined : item.code, keywords: [item.code, item.label, ...Object.values(translated)].filter((s): s is string => !!s) };
    }),
  ], [state.items, level, lang, any]);
  const manual = manualLocationCode(query, level);
  const choose = (next: TnbLocation | null) => {
    onChange(next);
    setOpen(false);
    anchor.current?.focus();
  };
  const loading = state.status === "loading";
  let failure: string;
  switch (state.errorCode) {
    case "tnb_locations_invalid_request": failure = t("tnbGeo.invalid"); break;
    case "tnb_locations_timeout": failure = t("tnbGeo.timeout"); break;
    case "tnb_locations_route_failed": failure = t("tnbGeo.routeFailed"); break;
    case "tnb_locations_whitelist_required":
      failure = route === "first_hop" ? t("tnbGeo.whitelistFirstHop") : route === "system" ? t("tnbGeo.whitelistSystem") : t("tnbGeo.whitelistDirect");
      break;
    case "tnb_locations_auth_required":
    case "tnb_locations_http_status": failure = t("tnbGeo.refused"); break;
    case "tnb_locations_too_large":
    case "tnb_locations_invalid_response": failure = t("tnbGeo.invalidResponse"); break;
    case "tnb_locations_busy": failure = t("tnbGeo.busy"); break;
    default:
      failure = t("tnbGeo.failed", { route: route === "first_hop" ? t("tnb.firstHop") : route === "system" ? t("tnb.system") : t("tnb.direct") });
  }
  const notice = onLoad && (state.status !== "ready" || state.items.length === 0);
  return (
    <div className="flex min-w-0 flex-col gap-[6px]" data-provider-location={level} data-tnb-location={onLoad ? level : undefined}>
      <Label as="span" id={labelId} onClick={() => anchor.current?.focus()}>{label}</Label>
      <Button ref={anchor} variant="neutral" mode="stroke" size="xsmall" className="w-full" contentAlign="start" rightIcon={<ChevronDownIcon className="size-3.5" />} aria-labelledby={labelId} aria-haspopup="dialog" aria-expanded={open} disabled={disabled} onClick={() => {
        if (!open) {
          setQuery("");
          if (state.status === "idle" || state.status === "error") onLoad?.();
        }
        setOpen(!open);
      }}>
        {value ? display(state.items.find((item) => item.code === value.code) ?? value) : any}
      </Button>
      <Popover open={open && !disabled} onOpenChange={setOpen} anchorRef={anchor} align="start" aria-label={label} className="w-[min(560px,calc(var(--viewport-w)-2rem))] max-w-[calc(var(--viewport-w)-2rem)] p-0">
        <Combobox
          aria-label={searchLabel}
          placeholder={searchLabel}
          options={options}
          query={query}
          onQueryChange={setQuery}
          value={value?.code ?? "0"}
          maxListHeight={220}
          emptyText={t("tnbGeo.noMatch")}
          onCreate={manual ? () => {
            const known = state.items.find((item) => item.code.toLowerCase() === manual.toLowerCase());
            choose(known ?? { code: manual, label: manual });
          } : undefined}
          createLabel={(name) => t("provider.useEndpoint", { name })}
          onChange={(code) => {
            const item = state.items.find((entry) => entry.code === code);
            if (code === "0") choose(null);
            else if (item) choose(item);
          }}
        />
        {!onLoad && <p className="m-0 border-t border-stroke-soft-200 px-3 py-2 text-help text-text-sub-600">{t("provider.geoNamesHint")}</p>}
        {notice && <div className="px-3 py-2" role={state.status === "error" ? "alert" : "status"}>
          {loading && <p className="m-0 text-secondary text-text-soft-400">{t("tnbGeo.loading")}</p>}
          {state.status === "error" && <div className="flex flex-col gap-2"><p className="m-0 text-secondary text-error-text">{failure}</p><Button size="xsmall" variant="neutral" mode="stroke" disabled={loading} onClick={onLoad}>{t("tnbGeo.retry")}</Button></div>}
          {state.status === "ready" && state.items.length === 0 && <p className="m-0 text-secondary text-text-soft-400">{t("tnbGeo.noLocations")}</p>}
          {state.status === "unavailable" && <p className="m-0 text-secondary text-text-soft-400">{t("tnbGeo.unavailable")}</p>}
        </div>}
      </Popover>
    </div>
  );
}
