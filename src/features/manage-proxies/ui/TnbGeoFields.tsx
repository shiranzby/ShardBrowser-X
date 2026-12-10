import { useCallback } from "react";
import { tnbProxyLocations, type TnbLocation, type TnbLocationsRequest } from "../../../entities/proxy";
import { ProviderLocationPicker, type ProviderLocationState } from "./ProviderLocationPicker";
import { useTnbLocations } from "./useTnbLocations";

export type TnbGeo = { country: TnbLocation | null; region: TnbLocation | null; city: TnbLocation | null };

function useLocations(request: TnbLocationsRequest) {
  const { server, route, first_hop_proxy_id, level, country, state } = request;
  const effectiveFirstHop = route === "first_hop" ? first_hop_proxy_id : undefined;
  const key = JSON.stringify([server.trim(), route, effectiveFirstHop ?? "", level, country ?? "", state ?? ""]);
  const fetch = useCallback(async (): Promise<ProviderLocationState> => {
    const result = await tnbProxyLocations({
      server: server.trim(),
      route,
      ...(effectiveFirstHop ? { first_hop_proxy_id: effectiveFirstHop } : {}),
      level,
      country,
      state,
    });
    return { status: result.supported ? "ready" : "unavailable", items: result.items.filter((entry) => entry.code && entry.code !== "0") };
  }, [server, route, effectiveFirstHop, level, country, state]);
  return { ...useTnbLocations(key, fetch), key };
}

export function TnbGeoFields({ server, route, firstHopProxyId, value, disabled, onChange }: {
  server: string;
  route: TnbLocationsRequest["route"];
  firstHopProxyId?: string;
  value: TnbGeo;
  disabled: boolean;
  onChange: (geo: TnbGeo) => void;
}) {
  const country = useLocations({ server, route, first_hop_proxy_id: firstHopProxyId, level: "country" });
  const region = useLocations({ server, route, first_hop_proxy_id: firstHopProxyId, level: "state", country: value.country?.code });
  const city = useLocations({ server, route, first_hop_proxy_id: firstHopProxyId, level: "city", country: value.country?.code, state: value.region?.code });
  return (
    <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[460px]/provider:grid-cols-3" data-tnb-geo>
      <ProviderLocationPicker key={country.key} level="country" value={value.country} state={country.state} route={route} disabled={disabled} onLoad={country.load} onChange={(next) => onChange({ country: next, region: null, city: null })} />
      <ProviderLocationPicker key={region.key} level="region" value={value.region} state={region.state} route={route} disabled={disabled || !value.country} onLoad={region.load} onChange={(next) => onChange({ ...value, region: next, city: null })} />
      <ProviderLocationPicker key={city.key} level="city" value={value.city} state={city.state} route={route} disabled={disabled || !value.region} onLoad={city.load} onChange={(next) => onChange({ ...value, city: next })} />
    </div>
  );
}
