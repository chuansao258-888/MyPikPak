import { Input } from "../../../components";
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
          <label className="mp-batch-check">
            <input type="checkbox" checked={rule.regex} onChange={(event) => onChange({ regex: event.target.checked })} />
            <span>{t.regexLabel}</span>
          </label>
          <label className="mp-batch-check">
            <input type="checkbox" checked={rule.caseSensitive}
              onChange={(event) => onChange({ caseSensitive: event.target.checked })} />
            <span>{t.caseSensitiveLabel}</span>
          </label>
        </>
      ) : null}

      {rule.kind === "add" ? (
        <>
          <fieldset className="mp-batch-radios">
            <legend>{t.positionLabel}</legend>
            <label><input type="radio" name={`${rule.id}-position`} checked={rule.position === "prefix"}
              onChange={() => onChange({ position: "prefix" })} />{t.prefixLabel}</label>
            <label><input type="radio" name={`${rule.id}-position`} checked={rule.position === "suffix"}
              onChange={() => onChange({ position: "suffix" })} />{t.suffixLabel}</label>
          </fieldset>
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
          <fieldset className="mp-batch-radios">
            <legend>{t.deleteModeLabel}</legend>
            <label><input type="radio" name={`${rule.id}-delete`} checked={rule.mode === "start"}
              onChange={() => onChange({ mode: "start" })} />{t.deleteStartLabel}</label>
            <label><input type="radio" name={`${rule.id}-delete`} checked={rule.mode === "end"}
              onChange={() => onChange({ mode: "end" })} />{t.deleteEndLabel}</label>
            <label><input type="radio" name={`${rule.id}-delete`} checked={rule.mode === "brackets"}
              onChange={() => onChange({ mode: "brackets" })} />{t.deleteBracketsLabel}</label>
          </fieldset>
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
        <fieldset className="mp-batch-radios">
          <legend>{t.caseModeLabel}</legend>
          <label><input type="radio" name={`${rule.id}-case`} checked={rule.mode === "upper"}
            onChange={() => onChange({ mode: "upper" })} />{t.upperLabel}</label>
          <label><input type="radio" name={`${rule.id}-case`} checked={rule.mode === "lower"}
            onChange={() => onChange({ mode: "lower" })} />{t.lowerLabel}</label>
          <label><input type="radio" name={`${rule.id}-case`} checked={rule.mode === "capitalize"}
            onChange={() => onChange({ mode: "capitalize" })} />{t.capitalizeLabel}</label>
        </fieldset>
      ) : null}

      {issue ? <p className="mp-batch-rule-error" role="alert">{issue}</p> : null}
    </div>
  );
}
