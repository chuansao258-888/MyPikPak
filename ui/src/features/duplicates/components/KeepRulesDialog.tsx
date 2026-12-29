import { useEffect, useId, useRef, useState } from "react";
import {
  Button,
  Dialog,
  FolderPickerDialog,
  Icon,
  IconButton,
  MenuItem,
  OrderedRuleList,
} from "../../../components";
import { DriveMenu, DriveMenuSeparator } from "../../../components/DriveMenu";
import {
  KEEP_RULES_MAX,
  cloneKeepRules,
  defaultKeepRules,
  isFolderRuleKind,
  type KeepRule,
  type KeepRuleKind,
} from "../../../domain/keepRules";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.duplicates;

type FolderList = (input: {
  expectedSessionId: string;
  parentId: string | null;
  cursor?: string | null;
}) => Promise<{ items: { id: string; name: string }[]; nextCursor: string | null }>;

interface RuleOption {
  kind: KeepRuleKind;
  label: string;
  group: "keep" | "delete";
  folder?: boolean;
}

const RULE_OPTIONS: readonly RuleOption[] = [
  { kind: "keepWork", label: t.ruleKeepWork, group: "keep" },
  { kind: "keepFolder", label: t.ruleInFolderOption, group: "keep", folder: true },
  { kind: "keepOldest", label: t.ruleKeepOldest, group: "keep" },
  { kind: "keepNewest", label: t.ruleKeepNewest, group: "keep" },
  { kind: "keepDeepest", label: t.ruleKeepDeepest, group: "keep" },
  { kind: "deleteRoot", label: t.ruleDeleteRoot, group: "delete" },
  { kind: "deleteSingle", label: t.ruleDeleteSingle, group: "delete" },
  { kind: "deleteFolder", label: t.ruleInFolderOption, group: "delete", folder: true },
  { kind: "deleteCopyName", label: t.ruleDeleteCopyName, group: "delete" },
];

function ruleId(rule: KeepRule): string {
  return JSON.stringify([rule.kind, isFolderRuleKind(rule.kind) ? rule.folder?.id : null]);
}

function ruleDescription(rule: KeepRule): string {
  if (rule.kind === "keepFolder") return t.ruleKeepFolder(rule.folder?.name ?? "");
  if (rule.kind === "deleteFolder") return t.ruleDeleteFolder(rule.folder?.name ?? "");
  return RULE_OPTIONS.find((option) => option.kind === rule.kind)?.label ?? "";
}

interface KeepRulesDialogProps {
  open: boolean;
  rules: readonly KeepRule[];
  sessionId: string;
  listFolders?: FolderList;
  onCancel: () => void;
  onSave: (rules: KeepRule[]) => void;
}

// reuse-ignore: this edits a draft rule list; SortMenu chooses one sort option
export function KeepRulesDialog({
  open,
  rules,
  sessionId,
  listFolders,
  onCancel,
  onSave,
}: KeepRulesDialogProps) {
  const [draft, setDraft] = useState<KeepRule[]>(() => cloneKeepRules(rules));
  const titleId = useId();
  const [menuAnchor, setMenuAnchor] = useState<HTMLButtonElement | null>(null);
  const [picker, setPicker] = useState<{ id: string | null; kind: KeepRuleKind } | null>(null);
  const wasOpen = useRef(false);

  useEffect(() => {
    if (open && !wasOpen.current) setDraft(cloneKeepRules(rules));
    wasOpen.current = open;
  }, [open, rules]);

  const move = (id: string, direction: -1 | 1) => {
    const index = draft.findIndex((rule) => ruleId(rule) === id);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= draft.length) return;
    setDraft((current) => {
      const next = [...current];
      [next[index], next[target]] = [next[target]!, next[index]!];
      return next;
    });
  };

  const choose = (option: RuleOption) => {
    setMenuAnchor(null);
    if (option.folder) {
      setPicker({ id: null, kind: option.kind });
      return;
    }
    setDraft((current) => [...current, { kind: option.kind }]);
  };

  const replaceFolder = (id: string) => {
    const rule = draft.find((item) => ruleId(item) === id);
    if (rule) setPicker({ id, kind: rule.kind });
  };

  const items = draft.map((rule) => ({
    id: ruleId(rule),
    tag: rule.kind.startsWith("keep") ? t.keepRuleGroup : t.deleteRuleGroup,
    tagTone: rule.kind.startsWith("keep") ? "keep" as const : "delete" as const,
    content: <span className="mp-keep-rule-text">{ruleDescription(rule)}</span>,
    actions: isFolderRuleKind(rule.kind) ? (
      <IconButton
        size="sm"
        label={t.changeFolder}
        disabled={!listFolders}
        onClick={() => replaceFolder(ruleId(rule))}
      >
        <Icon name="folder" size={15} />
      </IconButton>
    ) : null,
  }));

  const menuOptions = (group: RuleOption["group"]) => RULE_OPTIONS
    .filter((option) => option.group === group)
    .map((option) => {
      const plainUsed = !option.folder && draft.some((rule) => rule.kind === option.kind);
      const unavailable = draft.length >= KEEP_RULES_MAX || plainUsed || (Boolean(option.folder) && !listFolders);
      return (
        <MenuItem
          key={option.kind}
          disabled={unavailable}
          onClick={() => choose(option)}
        >
          {option.label}
        </MenuItem>
      );
    });

  return (
    <>
      <Dialog
        open={open}
        labelledBy={titleId}
        className="mp-keep-rules-dialog"
        bodyClassName="mp-keep-rules-body"
        onClose={onCancel}
        footer={(
          <>
            <Button variant="secondary" onClick={onCancel}>{t.cancel}</Button>
            <Button variant="primary" data-dialog-confirm onClick={() => onSave(cloneKeepRules(draft))}>
              {t.save}
            </Button>
          </>
        )}
      >
        <header className="mp-dialog-header"><h2 id={titleId}>{t.keepRulesTitle}</h2></header>
        <div className="mp-dialog-body mp-keep-rules-body">
        <p className="mp-keep-rules-intro">{t.keepRulesIntro}</p>
        <div className="mp-keep-rules-lock">
          <Icon name="lock" size={15} />
          <span>{t.protectedRule}</span>
        </div>
        <OrderedRuleList
          ariaLabel={t.keepRulesTitle}
          items={items}
          actionVariant="icon"
          moveUpLabel={t.moveRuleUp}
          moveDownLabel={t.moveRuleDown}
          removeLabel={t.removeRule}
          onMove={move}
          onReorder={(fromIndex, toIndex) => {
            if (fromIndex === toIndex) return;
            setDraft((current) => {
              const next = [...current];
              const [moved] = next.splice(fromIndex, 1);
              if (!moved) return current;
              next.splice(toIndex, 0, moved);
              return next;
            });
          }}
          onRemove={(id) => {
            setDraft((current) => current.filter((rule) => ruleId(rule) !== id));
          }}
        />
        <div className="mp-keep-rules-tools">
          <Button
            variant="secondary"
            size="sm"
            aria-haspopup="menu"
            aria-expanded={Boolean(menuAnchor)}
            onClick={(event) => setMenuAnchor(menuAnchor ? null : event.currentTarget)}
          >
            <Icon name="plus" size={14} />
            {t.addRule}
          </Button>
          <Button variant="ghost" size="sm" onClick={() => setDraft(defaultKeepRules())}>
            {t.resetRules}
          </Button>
          <span className="mp-keep-rules-fallback">{t.rulesFallback}</span>
        </div>
        {menuAnchor ? (
          <DriveMenu
            anchor={menuAnchor}
            label={t.addRule}
            className="mp-context-menu mp-keep-rules-add-menu"
            placement="bottom-start"
            onClose={(restoreFocus) => {
              if (restoreFocus) menuAnchor.focus({ preventScroll: true });
              setMenuAnchor(null);
            }}
          >
            <div className="mp-sort-heading">{t.keepRuleGroup}</div>
            {menuOptions("keep")}
            <DriveMenuSeparator />
            <div className="mp-sort-heading">{t.deleteRuleGroup}</div>
            {menuOptions("delete")}
          </DriveMenu>
        ) : null}
        </div>
      </Dialog>
      {listFolders ? (
        <FolderPickerDialog
          open={open && picker !== null}
          mode="move"
          sourceIds={[]}
          allowRoot={false}
          sessionId={sessionId}
          labels={t.folderPicker}
          listFolders={listFolders}
          onClose={() => setPicker(null)}
          onConfirm={(folder) => {
            if (!picker || folder.id === null) return;
            const nextRule: KeepRule = {
              kind: picker.kind,
              folder: { id: folder.id, name: folder.name },
            };
            setDraft((current) => {
              if (current.some((rule) => ruleId(rule) === ruleId(nextRule) && ruleId(rule) !== picker.id)) return current;
              if (picker.id === null) return [...current, nextRule];
              return current.map((rule) => ruleId(rule) === picker.id ? nextRule : rule);
            });
            setPicker(null);
          }}
        />
      ) : null}
    </>
  );
}
