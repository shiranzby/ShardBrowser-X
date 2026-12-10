import { useRef } from "react";
import { IconButton, useLatched } from "@proxyshard/shardx-ui-kit";
import { CloseIcon } from "../../shared/icons";
import { useProxy, useSelectedVisibleProxies } from "../../entities/proxy";
import { useRightsChange } from "../../entities/space";
import { useT } from "../../shared/i18n";
import { focusProxyRow } from "../../shared/lib/focusRow";
import { useDialogLife } from "../../shared/lib/useDialogLife";
import { BulkBarFrame } from "../../shared/ui/BulkBarFrame";
import { CommandButton, ariaOf, barCommands, capOf } from "../../features/commands";
import { command } from "../../shared/commands";
import { ProxyChainPolicyBulkPicker, ProxyFolderBulkPicker, proxyRowAnchorPoint } from "./ProxyBulkPickers";

/// The Proxies selection bar, floating at the bottom of the list column as on
/// Profiles: Test, Assign to profiles, Move to folder, Proxy chain, Export, Delete,
/// from the command registry (E4). It counts and acts on the selected proxies the list shows.
export function ProxyBulkBar() {
  const t = useT();
  useRightsChange();
  const shown = useSelectedVisibleProxies();
  const count = shown.length;
  const clearSelected = useProxy((s) => s.clearSelected);
  const bulkPicker = useProxy((s) => s.bulkPicker);
  const setBulkPicker = useProxy((s) => s.setBulkPicker);
  const folderButton = useRef<HTMLButtonElement>(null);
  const policyButton = useRef<HTMLButtonElement>(null);
  const folderOpen = bulkPicker?.kind === "folder" && (bulkPicker.from !== "bar" || count > 0) ? bulkPicker : null;
  const folderLife = useDialogLife(folderOpen != null);
  const folderShown = useLatched(folderOpen);
  const policyOpen = bulkPicker?.kind === "chainPolicy" && (bulkPicker.from !== "bar" || count > 0) ? bulkPicker : null;
  const policyLife = useDialogLife(policyOpen != null);
  const policyShown = useLatched(policyOpen);
  // Through its exit it keeps the selection it showed (no button dims while it fades).
  const subject = useLatched(count > 0 ? { ids: shown.map((p) => p.id) } : null) ?? { ids: [] };
  const clear = command("proxy.clearSelection");
  // The count it showed stays through the exit, not "0 selected".
  const label = useLatched(count > 0 ? t("bulkActionsBar.selectedCount", { n: count }) : null) ?? "";
  return (
    <>
      <BulkBarFrame
        open={count > 0}
        label={label}
        onClosedWithFocus={() => focusProxyRow(useProxy.getState().activeId, { ifLost: true, orTabbable: true })}
      >
        {(narrow) => (
          <>
            <span className="mr-1.5 text-secondary font-medium text-text-strong-950 tabular-nums">{label}</span>
            {barCommands("proxies").map((c) => (
              <CommandButton
                key={c.id}
                command={c}
                subject={subject}
                from="bulkBar"
                narrow={narrow}
                {...(c.id === "proxy.moveFolder"
                  ? { buttonRef: folderButton, "aria-haspopup": "dialog" as const, "aria-expanded": folderOpen != null }
                  : c.id === "proxy.setChainPolicy"
                    ? { buttonRef: policyButton, "aria-haspopup": "dialog" as const, "aria-expanded": policyOpen != null }
                    : {})}
              />
            ))}
            <IconButton
              label={clear.label(count)}
              shortcut={capOf(clear)}
              aria-keyshortcuts={ariaOf(clear)}
              icon={<CloseIcon className="size-3.5" />}
              size="3xsmall"
              onClick={clearSelected}
            />
          </>
        )}
      </BulkBarFrame>
      {folderLife.mounted && folderShown && (
        <ProxyFolderBulkPicker
          key={folderLife.session}
          open={folderOpen != null}
          proxyIds={folderShown.proxyIds}
          {...(folderShown.from === "bar" && count > 0
            ? { anchorRef: folderButton }
            : { anchorPoint: proxyRowAnchorPoint(folderShown.proxyIds[0]) })}
          onClose={() => setBulkPicker(null)}
        />
      )}
      {policyLife.mounted && policyShown && (
        <ProxyChainPolicyBulkPicker
          key={policyLife.session}
          open={policyOpen != null}
          proxyIds={policyShown.proxyIds}
          {...(policyShown.from === "bar" && count > 0
            ? { anchorRef: policyButton }
            : { anchorPoint: proxyRowAnchorPoint(policyShown.proxyIds[0]) })}
          onClose={() => setBulkPicker(null)}
        />
      )}
    </>
  );
}
