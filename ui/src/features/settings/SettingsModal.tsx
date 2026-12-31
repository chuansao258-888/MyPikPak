import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ActionButton, Button, Dialog, Icon, InlineNotice, NavIndicator, useNavIndicator, type IconName } from "../../components";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import {
  runInterruptibleAnimation,
  VIEW_SWITCH_KEYFRAMES,
  VIEW_SWITCH_OPTIONS,
  VIEW_SWITCH_REDUCED_KEYFRAMES,
} from "../../components/motion";
import { formatByteSize } from "../../domain/format";
import { zhCN } from "../../locales/zh-CN";
import type { useSettings } from "./hooks/useSettings";
import { AboutSection } from "./sections/AboutSection";
import { AppearanceSection } from "./sections/AppearanceSection";
import { BasicSection } from "./sections/BasicSection";
import { DownloadSection } from "./sections/DownloadSection";
import { NotificationsSection } from "./sections/NotificationsSection";
import { ProxySection } from "./sections/ProxySection";
import { TransferSection } from "./sections/TransferSection";
import type { SettingsCategoryId, SettingsPort } from "./state/types";
import type { SiteVerificationPort } from "./components/SiteVerificationRow";

/** UI-16: every category keeps the shared icon set next to its label (DESIGN-PREF-14). */
const CATEGORY_ICONS: Record<SettingsCategoryId, IconName> = {
  basic: "settings",
  appearance: "sparkle",
  transfer: "upload",
  download: "download",
  notifications: "bell",
  proxy: "globe",
  about: "info",
};

export interface SettingsModalProps {
  open: boolean;
  port: SettingsPort;
  settings: ReturnType<typeof useSettings>;
  orderSettingGlobal?: boolean;
  viewSettingGlobal?: boolean;
  onToggleOrderGlobal?: () => void;
  onToggleViewGlobal?: () => void;
  originElement?: HTMLElement | null;
  libraryPort?: SiteVerificationPort;
  sessionId?: string;
  onClose: () => void;
}

export function SettingsModal({
  open,
  port,
  settings,
  orderSettingGlobal = false,
  viewSettingGlobal = false,
  onToggleOrderGlobal,
  onToggleViewGlobal,
  originElement,
  libraryPort,
  sessionId,
  onClose,
}: SettingsModalProps) {
  const [activeCategory, setActiveCategory] = useState<SettingsCategoryId>("basic");
  const { categories, snapshot, values, loading, loadError } = settings;
  const [subtitleAiConfirm, setSubtitleAiConfirm] = useState<{ origin: HTMLElement } | null>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const fadeAnimRef = useRef<Animation | null>(null);
  const contentPhase = loading && !values ? "loading" : loadError || !snapshot || !values ? "error" : "ready";
  const transitionKey = `${activeCategory}:${contentPhase}`;
  const prevCategoryRef = useRef<SettingsCategoryId>(activeCategory);
  const prevTransitionKeyRef = useRef<string>(transitionKey);
  const { listRef: settingsNavRef, indicatorRef } = useNavIndicator({
    activeKey: activeCategory,
    itemCount: categories.length,
    activeSelector: '[aria-current="true"]',
  });

  useEffect(() => {
    if (categories.length > 0 && !categories.includes(activeCategory)) {
      setActiveCategory(categories[0]!);
    }
  }, [categories, activeCategory]);

  useLayoutEffect(() => {
    if (!open) {
      prevTransitionKeyRef.current = transitionKey;
      prevCategoryRef.current = activeCategory;
      return;
    }
    if (prevTransitionKeyRef.current === transitionKey) {
      return;
    }
    const categoryChanged = prevCategoryRef.current !== activeCategory;
    prevTransitionKeyRef.current = transitionKey;
    prevCategoryRef.current = activeCategory;
    if (categoryChanged && contentRef.current) {
      contentRef.current.scrollTop = 0;
    }
    if (contentPhase === "loading") {
      return;
    }
    // Shared non-overshooting view-switch motion (200 ms opacity + translateY(6px)),
    // triggered both when settings finish loading and when switching categories.
    runInterruptibleAnimation(
      contentRef.current,
      fadeAnimRef,
      VIEW_SWITCH_KEYFRAMES,
      VIEW_SWITCH_REDUCED_KEYFRAMES,
      VIEW_SWITCH_OPTIONS,
    );
  }, [activeCategory, contentPhase, open, transitionKey]);

  useEffect(() => {
    return () => {
      fadeAnimRef.current?.cancel();
    };
  }, []);

  const t = zhCN.settings;

  const renderSection = () => {
    if (loading && !values) {
      return (
        <div className="mp-settings-loading" role="status" aria-live="polite">
          <span className="mp-settings-loading-sr">{t.loading}</span>
          <div className="mp-settings-skeleton-group" aria-hidden="true" />
          {[0, 1, 2, 3].map((row) => (
            <div key={row} className="mp-setting-row mp-settings-skeleton-row" aria-hidden="true">
              <div className="mp-setting-row-main">
                <div className="mp-setting-row-text mp-settings-skeleton-text">
                  <span className="mp-settings-skeleton-bar mp-settings-skeleton-bar--title" />
                  <span className="mp-settings-skeleton-bar mp-settings-skeleton-bar--desc" />
                </div>
                <span className="mp-settings-skeleton-pill" />
              </div>
            </div>
          ))}
        </div>
      );
    }
    if (loadError || !snapshot || !values) {
      return (
        <InlineNotice
          tone="error"
          message={t.loadError}
          action={
            <Button variant="secondary" size="sm" pending={settings.loading} onClick={() => void settings.reload()}>
              {t.retry}
            </Button>
          }
        />
      );
    }

    switch (activeCategory) {
      case "basic":
        return (
          <BasicSection
            values={values}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            orderSettingGlobal={orderSettingGlobal}
            viewSettingGlobal={viewSettingGlobal}
            onToggleOrderGlobal={onToggleOrderGlobal}
            onToggleViewGlobal={onToggleViewGlobal}
            onUpdate={(k, v) => void settings.updatePreference(k, v)}
          />
        );
      case "appearance":
        return (
          <AppearanceSection
            values={values}
            canPickWallpaper={Boolean(port.pickWallpaper)}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            onPreview={settings.previewAppearance}
            onUpdate={(k, v) => void settings.updatePreference(k, v)}
            onPickWallpaper={() => void settings.pickWallpaper()}
          />
        );
      case "transfer":
        return (
          <TransferSection
            values={values}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            onUpdate={(k, v) => void settings.updatePreference(k, v)}
          />
        );
      case "download":
        return (
          <DownloadSection
            values={values}
            canPickDirectory={Boolean(port.pickDirectory)}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            onUpdate={(k, v) => void settings.updatePreference(k, v)}
            onPickDirectory={() => void settings.pickDirectory()}
            subtitleAi={settings.subtitleAi}
            onDeleteSubtitleAi={(origin) => setSubtitleAiConfirm({ origin })}
          />
        );
      case "notifications":
        return (
          <NotificationsSection
            values={values}
            notificationPermission={snapshot.summary.notificationPermission}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            onUpdate={(k, v) => void settings.updatePreference(k, v)}
          />
        );
      case "proxy":
        return (
          <ProxySection
            values={values}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            onTestAndSave={settings.testAndSaveProxy}
          />
        );
      case "about":
        return (
          <AboutSection
            appVersion={snapshot.summary.appVersion}
            buildChannel={snapshot.summary.buildChannel}
            canOpenLogs={Boolean(port.openLogsDir)}
            canToggleDebugLogging={Boolean(port.setDebugLogging)}
            diagnosticsStatus={settings.diagnosticsStatus}
            diagnosticsBusy={settings.diagnosticsBusy}
            diagnosticsError={settings.diagnosticsError}
            onOpenLogsDir={() => void settings.openLogsDir()}
            onToggleDebugLogging={(next) => void settings.setDebugLogging(next)}
            canExportDiagnostics={Boolean(port.exportDiagnosticsBundle)}
            exportingDiagnostics={settings.diagnosticsExporting}
            exportFolderLabel={settings.diagnosticsExportFolder}
            exportError={settings.diagnosticsExportError}
            onExportDiagnostics={() => void settings.exportDiagnosticsBundle()}
            cacheBytes={snapshot.summary.cacheBytes}
            canClearCache={Boolean(port.clearCache)}
            cacheClearing={settings.cacheClearing}
            cacheClearedMsg={settings.cacheClearedMsg}
            onClearCache={settings.clearCache}
            libraryPort={libraryPort}
            sessionId={sessionId}
          />
        );
    }
  };

  const ai = settings.subtitleAi;

  return (
    <>
    <Dialog
      open={open}
      labelledBy="mp-settings-title"
      closeLabel={zhCN.common.close}
      title={
        <h2 key={activeCategory} className="mp-settings-category-heading mp-settings-category-heading--enter">
          {t.categories[activeCategory]}
        </h2>
      }
      className="mp-settings-dialog"
      headerClassName="mp-settings-content-header mp-settings-dialog-header"
      originElement={originElement}
      onClose={onClose}
    >
      <div className="mp-settings-layout">
        <aside className="mp-settings-nav-col">
          <div className="mp-settings-nav-header">
            <h2 id="mp-settings-title" className="mp-settings-title">{t.title}</h2>
          </div>
          <nav ref={settingsNavRef} className="mp-settings-nav" aria-label={t.navAriaLabel}>
            <NavIndicator indicatorRef={indicatorRef} className="mp-settings-nav-indicator" />
            {categories.map((cat) => {
              const active = cat === activeCategory;
              return (
                <ActionButton intent="row"
                  key={cat}
                  className={`mp-settings-nav-item ${active ? "mp-settings-nav-item--active" : ""}`}
                  aria-current={active ? "true" : undefined}
                  onClick={() => setActiveCategory(cat)}
                >
                  <Icon name={CATEGORY_ICONS[cat]} size={16} />
                  <span>{t.categories[cat]}</span>
                </ActionButton>
              );
            })}
          </nav>
        </aside>

        <section className="mp-settings-content-col" aria-label={t.categories[activeCategory]}>
          <div className="mp-settings-scroll" ref={contentRef}>
            {snapshot && snapshot.recoveredKeys.length > 0 ? (
              <div className="mp-settings-top-notice">
                <InlineNotice tone="warning" message={t.recoveredNotice(snapshot.recoveredKeys)} />
              </div>
            ) : null}
            {renderSection()}
          </div>
        </section>
      </div>
    </Dialog>
    {/* A sibling: inside the settings dialog its cancel and Escape would reach that dialog too. */}
    {open && subtitleAiConfirm && ai ? (
      <ConfirmDialog
        tier="destructive"
        title={t.download.subtitleAiConfirmTitle}
        body={t.download.subtitleAiConfirmBody(formatByteSize(ai.installedBytes, "file", "", { compact: true }), ai.busy)}
        confirmLabel={t.download.subtitleAiDelete}
        cancelLabel={t.download.subtitleAiCancel}
        originElement={subtitleAiConfirm.origin}
        onConfirm={() => {
          setSubtitleAiConfirm(null);
          void settings.deleteSubtitleAi();
        }}
        onClose={() => setSubtitleAiConfirm(null)}
      />
    ) : null}
    </>
  );
}
