import { useEffect } from "react";
import { useNav } from "../../shared/model/navigation";
export function ProxyShardPage() {
  useEffect(() => {
    void useNav.getState().openSettings("proxy");
  }, []);
  return null;
}
