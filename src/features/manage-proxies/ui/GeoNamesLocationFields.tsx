import { useMemo } from "react";
import regions from "../data/geonames-regions.json";
import { ProviderLocationPicker, type ProviderLocationState } from "./ProviderLocationPicker";
import type { TnbLocation } from "../../../entities/proxy";

type RegionIndex = Record<string, Record<string, string[]>>;
const index = regions as RegionIndex;
const countries = Object.keys(index).sort().map((code) => ({ code, label: code }));

export type GeoNamesLocationValue = {
  country: string;
  state: string;
  city: string;
};

type Props = {
  value: GeoNamesLocationValue;
  onChange: (value: GeoNamesLocationValue) => void;
  disabled?: boolean;
};

function location(name: string): TnbLocation {
  return { code: name, label: name };
}

function ready(items: TnbLocation[]): ProviderLocationState {
  return { status: "ready", items };
}

export function GeoNamesLocationFields({ value, onChange, disabled = false }: Props) {
  const states = useMemo(() => Object.keys(index[value.country] ?? {}).sort().map(location), [value.country]);
  const cities = useMemo(() => (index[value.country]?.[value.state] ?? []).map(location), [value.country, value.state]);

  return (
    <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[460px]/provider:grid-cols-3" data-geonames-location>
      <ProviderLocationPicker
        level="country"
        value={value.country ? location(value.country) : null}
        state={ready(countries)}
        disabled={disabled}
        onChange={(next) => onChange({ country: next?.code ?? "", state: "", city: "" })}
      />
      <ProviderLocationPicker
        key={value.country}
        level="region"
        value={value.state ? location(value.state) : null}
        state={ready(states)}
        disabled={disabled || !value.country}
        onChange={(next) => onChange({ ...value, state: next?.code ?? "", city: "" })}
      />
      <ProviderLocationPicker
        key={`${value.country}/${value.state}`}
        level="city"
        value={value.city ? location(value.city) : null}
        state={ready(cities)}
        disabled={disabled || !value.country || !value.state.trim()}
        onChange={(next) => onChange({ ...value, city: next?.code ?? "" })}
      />
    </div>
  );
}
