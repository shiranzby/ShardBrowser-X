import { Input, SegmentControl } from "@proxyshard/shardx-ui-kit";
import { useT } from "../../../shared/i18n";
import { FieldGroup } from "../../../shared/ui/FieldGroup";
import { SelectField } from "../../../shared/ui/SelectField";

type SessionMode = "sticky" | "rotating" | "per_request";

export function ProviderSessionFields<M extends Exclude<SessionMode, "sticky">>({
  alternate, mode, minutes, count, maxMinutes, disabled, onMode, onMinutes, onCount, invalidCount,
  fixedCount = mode === "per_request", countDisabled = false, countPlaceholder, parametersDisabled = false, earlyRotation = false, onEarlyRotation,
}: {
  alternate: M;
  mode: "sticky" | M;
  minutes: string;
  count: string;
  maxMinutes: number;
  disabled: boolean;
  onMode: (mode: "sticky" | M) => void;
  onMinutes: (minutes: string) => void;
  onCount: (count: string) => void;
  invalidCount?: boolean;
  fixedCount?: boolean;
  countDisabled?: boolean;
  countPlaceholder?: string;
  parametersDisabled?: boolean;
  earlyRotation?: boolean;
  onEarlyRotation?: (enabled: boolean) => void;
}) {
  const t = useT();
  const noSession = disabled || parametersDisabled;
  const rotationDisabled = noSession || mode !== "sticky" || !onEarlyRotation;
  return (
    <div className="grid min-w-0 grid-cols-1 items-start gap-3 @min-[320px]/provider:grid-cols-2 @min-[570px]/provider:grid-cols-4" data-provider-session-fields>
      <SelectField<"sticky" | M> label={t("provider.sessionType")} value={mode} disabled={noSession}
        onChange={onMode}
        options={[
          { value: "sticky", label: t("provider.sessionSticky") },
          { value: alternate, label: alternate === "rotating" ? t("tnb.rotatingSession") : t("provider.sessionPerRequest") },
        ]} />
      <Input label={t("provider.sessionMinutes")} inputSize="xsmall" wrapperClassName="gap-[6px]" type="number" min={1} max={maxMinutes}
        step={1} value={mode === "sticky" ? minutes : ""} disabled={noSession || mode !== "sticky"}
        onChange={(e) => onMinutes(e.target.value)} />
      <Input label={t("provider.generationCount")}
        hint={invalidCount ? t("provider.generationCountRange") : undefined} inputSize="xsmall" wrapperClassName="gap-[6px]"
        type="number" min={1} max={1000} step={1} value={fixedCount ? "1" : count}
        placeholder={countPlaceholder}
        disabled={disabled || countDisabled || fixedCount} onChange={(e) => onCount(e.target.value)} />
      <FieldGroup label={t("provider.earlyRotation")}>
        {(labelId) => <SegmentControl aria-labelledby={labelId} size="xsmall" className="w-full *:flex-1"
          items={[
            { value: "yes", label: t("provider.earlyRotationYes"), disabled: rotationDisabled },
            { value: "no", label: t("provider.earlyRotationNo"), disabled: rotationDisabled },
          ]}
          value={mode === "sticky" && onEarlyRotation && earlyRotation ? "yes" : "no"}
          onChange={(value) => onEarlyRotation?.(value === "yes")} />}
      </FieldGroup>
    </div>
  );
}
