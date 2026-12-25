import { ActionButton, Button, Checkbox, EmptyState, Icon } from "../../../components";
import { InlineNotice } from "../../../components/InlineNotice";
import { zhCN } from "../../../locales/zh-CN";
import { ruleSummary, type RenameRule, type RenameRuleKind } from "../domain/rules";
import { RuleEditor } from "./RuleEditor";

interface RuleListProps {
  rules: readonly RenameRule[];
  issues: Map<string, string>;
  selectedId: string | null;
  keepExtension: boolean;
  onSelect(id: string): void;
  onAdd(kind: RenameRuleKind): void;
  onMove(id: string, direction: -1 | 1): void;
  onReorder(fromIndex: number, toIndex: number): void;
  onRemove(id: string): void;
  onUpdate(id: string, patch: Partial<RenameRule>): void;
  onKeepExtension(value: boolean): void;
}

const t = zhCN.batchRename;
const ADD_ORDER: { kind: RenameRuleKind; label: string }[] = [
  { kind: "replace", label: t.addReplace },
  { kind: "add", label: t.addAdd },
  { kind: "number", label: t.addNumber },
  { kind: "delete", label: t.addDelete },
  { kind: "case", label: t.addCase },
];

export function RuleList({
  rules, issues, selectedId, keepExtension, onSelect, onAdd, onMove, onReorder, onRemove, onUpdate, onKeepExtension,
}: RuleListProps) {
  return (
    <section className="mp-batch-rules" aria-label={t.rulesLabel}>
      <header className="mp-batch-rules-head">
        <h3>{t.rulesLabel}</h3>
        <Checkbox
          label={t.keepExtensionLabel}
          checked={keepExtension}
          onChange={onKeepExtension}
          className="mp-batch-check"
        />
      </header>
      <div className="mp-batch-add-row">
        {ADD_ORDER.map((item) => (
          <Button key={item.kind} variant="secondary" size="sm" className="mp-batch-add-btn" onClick={() => onAdd(item.kind)}>
            <Icon name="plus" size={12} />
            <span>{item.label}</span>
          </Button>
        ))}
      </div>
      {rules.length === 0 ? (
        <EmptyState icon="list" title={t.noRules} description={t.noRulesHint} />
      ) : (
        <ol className="mp-batch-rule-list">
          {rules.map((rule, index) => {
            const issue = issues.get(rule.id);
            return (
              <li key={rule.id} draggable
                className={`mp-batch-rule${selectedId === rule.id ? " is-selected" : ""}${issue ? " is-invalid" : ""}`}
                onDragStart={(event) => event.dataTransfer.setData("text/plain", String(index))}
                onDragOver={(event) => event.preventDefault()}
                onDrop={(event) => {
                  event.preventDefault();
                  const from = Number(event.dataTransfer.getData("text/plain"));
                  if (Number.isInteger(from)) onReorder(from, index);
                }}>
                <div className="mp-batch-rule-row">
                  <ActionButton intent="row" className="mp-batch-rule-title" onClick={() => onSelect(rule.id)}
                    aria-expanded={selectedId === rule.id}
                    aria-describedby={issue ? `mp-batch-rule-issue-${rule.id}` : undefined}>
                    <span className="mp-batch-rule-index">{index + 1}</span>
                    <span>{ruleSummary(rule)}</span>
                  </ActionButton>
                  <span className="mp-batch-rule-actions">
                    <Button variant="ghost" size="sm" aria-label={t.moveRuleUp} disabled={index === 0}
                      onClick={() => onMove(rule.id, -1)}><Icon name="chevron-up" size={14} /></Button>
                    <Button variant="ghost" size="sm" aria-label={t.moveRuleDown} disabled={index === rules.length - 1}
                      onClick={() => onMove(rule.id, 1)}><Icon name="chevron-down" size={14} /></Button>
                    <Button variant="ghost" size="sm" aria-label={t.removeRule}
                      onClick={() => onRemove(rule.id)}><Icon name="trash" size={14} /></Button>
                  </span>
                </div>
                {issue ? (
                  <div id={`mp-batch-rule-issue-${rule.id}`} className="mp-batch-rule-flag">
                    <InlineNotice tone="error" message={`${t.invalidRule}: ${issue}`} />
                  </div>
                ) : null}
                {selectedId === rule.id ? (
                  <RuleEditor rule={rule} issue={issue} onChange={(patch) => onUpdate(rule.id, patch)} />
                ) : null}
              </li>
            );
          })}
        </ol>
      )}
    </section>
  );
}