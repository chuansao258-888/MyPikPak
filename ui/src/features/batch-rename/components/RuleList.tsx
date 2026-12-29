import { Button, Checkbox, EmptyState, Icon, OrderedRuleList } from "../../../components";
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
        <OrderedRuleList
          ariaLabel={t.rulesLabel}
          items={rules.map((rule) => {
            const issue = issues.get(rule.id);
            return {
              id: rule.id,
              className: "mp-batch-rule",
              selected: selectedId === rule.id,
              invalid: Boolean(issue),
              describedBy: issue ? `mp-batch-rule-issue-${rule.id}` : undefined,
              content: <span>{ruleSummary(rule)}</span>,
              details: (
                <>
                  {issue ? (
                    <div id={`mp-batch-rule-issue-${rule.id}`} className="mp-batch-rule-flag">
                      <InlineNotice tone="error" message={`${t.invalidRule}: ${issue}`} />
                    </div>
                  ) : null}
                  {selectedId === rule.id ? (
                    <RuleEditor rule={rule} issue={issue} onChange={(patch) => onUpdate(rule.id, patch)} />
                  ) : null}
                </>
              ),
            };
          })}
          moveUpLabel={t.moveRuleUp}
          moveDownLabel={t.moveRuleDown}
          removeLabel={t.removeRule}
          onSelect={onSelect}
          onMove={onMove}
          onReorder={onReorder}
          onRemove={onRemove}
        />
      )}
    </section>
  );
}
