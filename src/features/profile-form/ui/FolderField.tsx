import { useRef, useState } from "react";
import { Combobox, Popover } from "@proxyshard/shardx-ui-kit";
import { FolderChip } from "../../../shared/ui/FolderChip";
import { PropertyButton, PropertyRow } from "../../../shared/ui/peek";
import { hasOwn } from "../../../shared/lib/utils";
import { useT } from "../../../shared/i18n";
import { useFolderMeta, useFolders } from "../../../entities/profile";
import { adminRefusal, inFolder, teamRefusal, useRightsChange } from "../../../entities/space";
import { ComboPopover } from "./fields";

/// The profile form's Folder: in personal space supports checking multiple
/// folders (like TagsField); in team/template mode keeps single-folder pick.
/// A name no Folder has yet is kept as typed until the form is saved.
export function FolderField({ value, values, onChange, onChangeMany, keep }: {
  value: string;
  values?: string[];
  onChange: (folder: string) => void;
  onChangeMany?: (folders: string[]) => void;
  /** The folder the profile is in now: staying there needs no right. */
  keep?: string;
}) {
  const t = useT();
  // In a team a profile goes only where Create is given, and only its admin makes a folder.
  useRightsChange();
  const refusedIn = (name: string) => (name === keep ? null : teamRefusal("create", inFolder(name)));
  const folders = useFolders();
  const metaByName = useFolderMeta((s) => s.byName);
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const anchor = useRef<HTMLButtonElement>(null);
  const colorOf = (name: string) => (hasOwn(metaByName, name) ? metaByName[name].color : null);

  if (values && onChangeMany) {
    const extra = values.filter((name) => name && !folders.includes(name));
    const allNames = [...folders, ...extra];
    const options = allNames.map((name) => ({
      value: name,
      label: name,
      content: <FolderChip name={name} color={colorOf(name)} />,
    }));
    const toggle = (name: string) => {
      onChangeMany(values.includes(name) ? values.filter((x) => x !== name) : [...values, name]);
    };
    const create = (typed: string) => {
      const name = typed.trim();
      if (!name) return;
      if (!values.includes(name)) onChangeMany([...values, name]);
      setQuery("");
    };
    return (
      <PropertyRow id="folder" label={t("peek.folder")}>
        {(labelId) => (
          <>
            <PropertyButton ref={anchor} labelledBy={labelId} empty={values.length === 0} wrap expanded={open} onClick={() => setOpen((v) => !v)}>
              {values.length > 0
                ? values.map((name) => <FolderChip key={name} name={name} color={colorOf(name)} />)
                : <span className="truncate">{t("peek.noFolder")}</span>}
            </PropertyButton>
            <Popover
              open={open}
              onOpenChange={(o) => { setOpen(o); if (!o) setQuery(""); }}
              anchorRef={anchor}
              align="start"
              aria-label={t("peek.folder")}
              className="w-[260px] p-0"
            >
              <Combobox
                multiple
                aria-label={t("peek.folder")}
                placeholder={t("folderPicker.find")}
                options={options}
                value={values}
                query={query}
                onQueryChange={setQuery}
                onChange={toggle}
                onCreate={adminRefusal() ? undefined : create}
                createLabel={(name) => t("folderPicker.create", { name })}
                emptyText={allNames.length === 0 ? t("folderPicker.empty") : undefined}
              />
            </Popover>
          </>
        )}
      </PropertyRow>
    );
  }

  const options = [
    { value: "", label: t("peek.noFolder"), disabled: !!refusedIn(""), hint: refusedIn("") ? t("rights.noCreateHere") : undefined },
    // A new one typed here shows with the rest until the form is saved.
    ...[...folders, ...(value && !folders.includes(value) ? [value] : [])].map((name) => ({
      value: name,
      label: name,
      content: <FolderChip name={name} color={colorOf(name)} />,
      disabled: !!refusedIn(name),
      hint: refusedIn(name) ? t("rights.noCreateHere") : undefined,
    })),
  ];
  return (
    <PropertyRow id="folder" label={t("peek.folder")}>
      {(labelId) => (
        <>
          <PropertyButton ref={anchor} labelledBy={labelId} empty={!value} expanded={open} onClick={() => setOpen((v) => !v)}>
            {value ? <FolderChip name={value} color={colorOf(value)} /> : <span className="truncate">{t("peek.noFolder")}</span>}
          </PropertyButton>
          <ComboPopover
            open={open} onOpenChange={setOpen} anchorRef={anchor} label={t("peek.folder")} value={value}
            options={options}
            placeholder={t("folderPicker.find")}
            onChange={(v) => { if (v !== value) onChange(v); }}
            onCreate={adminRefusal() ? undefined : (typed) => { const name = typed.trim(); if (name) onChange(name); }}
            createLabel={(name) => t("folderPicker.create", { name })}
          />
        </>
      )}
    </PropertyRow>
  );
}
