import { Checkbox, Input, SegmentedControl } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { RenameRule } from "../domain/rules";

interface RuleEditorProps {
  rule: RenameRule;
  issue?: string;
  onChange(patch: Partial<RenameRule>): void;
}

const t = zhCN.batchRename;

/** Inline editor for the selected rule. All changes are pure field updates. */
export function RuleEditor({ rule, issue, onChange }: RuleEditorProps) {
  return (
    <div className="mp-batch-rule-editor">
      {rule.kind === "replace" ? (
        <>
          <label className="mp-batch-field">
            <span>{t.findLabel}</span>
            <Input value={rule.find} onChange={(event) => onChange({ find: event.target.value })} />
          </label>
          <label className="mp-batch-field">
            <span>{t.replaceWithLabel}</span>
            <Input value={rule.replacement} onChange={(event) => onChange({ replacement: event.target.value })} />
          </label>
          <div className="mp-batch-check-row">
            <Checkbox
              label={t.regexLabel}
              checked={rule.regex}
              onChange={(regex) => onChange({ regex })}
              className="mp-batch-check"
            />
            <Checkbox
              label={t.caseSensitiveLabel}
              checked={rule.caseSensitive}
              onChange={(caseSensitive) => onChange({ caseSensitive })}
              className="mp-batch-check"
            />
          </div>
        </>
      ) : null}

      {rule.kind === "add" ? (
        <>
          <div className="mp-batch-segment-field">
            <span className="mp-batch-segment-label">{t.positionLabel}</span>
            <SegmentedControl
              className="mp-lit"
              ariaLabel={t.positionLabel}
              value={rule.position}
              onChange={(position) => onChange({ position })}
              options={[
                { value: "prefix", label: t.prefixLabel },
                { value: "suffix", label: t.suffixLabel },
              ]}
            />
          </div>
          <label className="mp-batch-field">
            <span>{t.textLabel}</span>
            <Input value={rule.text} onChange={(event) => onChange({ text: event.target.value })} />
          </label>
        </>
      ) : null}

      {rule.kind === "number" ? (
        <>
          <label className="mp-batch-field">
            <span>{t.templateLabel}</span>
            <Input value={rule.template} onChange={(event) => onChange({ template: event.target.value })}
              placeholder="{name} {n} / {n:2}" />
          </label>
          <div className="mp-batch-inline-fields">
            <label className="mp-batch-field">
              <span>{t.startLabel}</span>
              <Input type="number" value={rule.start}
                onChange={(event) => onChange({ start: Number(event.target.value) || 0 })} />
            </label>
            <label className="mp-batch-field">
              <span>{t.stepLabel}</span>
              <Input type="number" value={rule.step}
                onChange={(event) => onChange({ step: Number(event.target.value) || 1 })} />
            </label>
          </div>
        </>
      ) : null}

      {rule.kind === "delete" ? (
        <>
          <div className="mp-batch-segment-field">
            <span className="mp-batch-segment-label">{t.deleteModeLabel}</span>
            <SegmentedControl
              className="mp-lit"
              ariaLabel={t.deleteModeLabel}
              value={rule.mode}
              onChange={(mode) => onChange({ mode })}
              options={[
                { value: "start", label: t.deleteStartLabel },
                { value: "end", label: t.deleteEndLabel },
                { value: "brackets", label: t.deleteBracketsLabel },
              ]}
            />
          </div>
          {rule.mode !== "brackets" ? (
            <label className="mp-batch-field">
              <span>{t.countLabel}</span>
              <Input type="number" min={0} value={rule.count}
                onChange={(event) => onChange({ count: Math.max(0, Number(event.target.value) || 0) })} />
            </label>
          ) : null}
        </>
      ) : null}

      {rule.kind === "case" ? (
        <div className="mp-batch-segment-field">
          <span className="mp-batch-segment-label">{t.caseModeLabel}</span>
          <SegmentedControl
            className="mp-lit"
            ariaLabel={t.caseModeLabel}
            value={rule.mode}
            onChange={(mode) => onChange({ mode })}
            options={[
              { value: "upper", label: t.upperLabel },
              { value: "lower", label: t.lowerLabel },
              { value: "capitalize", label: t.capitalizeLabel },
            ]}
          />
        </div>
      ) : null}

      {issue ? <p className="mp-batch-rule-error" role="alert">{issue}</p> : null}
    </div>
  );
}
