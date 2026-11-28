import { useEffect, useRef, useState } from "react";
import { Button, Dialog, Icon, InlineNotice, NavIndicator, useNavIndicator } from "../../components";
import { runInterruptibleAnimation } from "../../components/motion";
import { zhCN } from "../../locales/zh-CN";
import type { useSettings } from "./hooks/useSettings";
import { AboutSection } from "./sections/AboutSection";
import { AppearanceSection } from "./sections/AppearanceSection";
import { BasicSection } from "./sections/BasicSection";
import { DownloadSection } from "./sections/DownloadSection";
import { LabsSection } from "./sections/LabsSection";
import { NotificationsSection } from "./sections/NotificationsSection";
import { ProxySection } from "./sections/ProxySection";
import { TransferSection } from "./sections/TransferSection";
import type { SettingsCategoryId, SettingsPort } from "./state/types";

export interface SettingsModalProps {
  open: boolean;
  port: SettingsPort;
  settings: ReturnType<typeof useSettings>;
  orderSettingGlobal?: boolean;
  viewSettingGlobal?: boolean;
  onToggleOrderGlobal?: () => void;
  onToggleViewGlobal?: () => void;
  originElement?: HTMLElement | null;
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
  onClose,
}: SettingsModalProps) {
  const [activeCategory, setActiveCategory] = useState<SettingsCategoryId>("basic");
  const { categories, snapshot, values, loading, loadError } = settings;
  const contentRef = useRef<HTMLDivElement>(null);
  const fadeAnimRef = useRef<Animation | null>(null);
  const prevCategoryRef = useRef<SettingsCategoryId>(activeCategory);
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

  useEffect(() => {
    if (prevCategoryRef.current === activeCategory) {
      return;
    }
    prevCategoryRef.current = activeCategory;
    // M-05 (same contract as AppShell's content slot): 140 ms opacity fade-in,
    // interruptible from the current opacity; reduced motion handled by the shared helper.
    runInterruptibleAnimation(
      contentRef.current,
      fadeAnimRef,
      [{ opacity: 0 }, { opacity: 1 }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: 140, easing: "cubic-bezier(0.2, 0, 0, 1)" },
    );
  }, [activeCategory]);

  useEffect(() => {
    return () => {
      fadeAnimRef.current?.cancel();
    };
  }, []);

  const t = zhCN.settings;

  const renderSection = () => {
    if (loading && !values) {
      return <p className="mp-settings-loading">{t.loading}</p>;
    }
    if (loadError || !snapshot || !values) {
      return (
        <InlineNotice
          tone="error"
          message={t.loadError}
          action={
            <Button variant="secondary" size="sm" onClick={() => void settings.reload()}>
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
          />
        );
      case "notifications":
        return (
          <NotificationsSection
            values={values}
            notificationPermission={snapshot.summary.notificationPermission}
            cacheBytes={snapshot.summary.cacheBytes}
            canClearCache={Boolean(port.clearCache)}
            cacheClearing={settings.cacheClearing}
            cacheClearedMsg={settings.cacheClearedMsg}
            savingKeys={settings.savingKeys}
            feedback={settings.feedback}
            onUpdate={(k, v) => void settings.updatePreference(k, v)}
            onClearCache={settings.clearCache}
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
      case "labs":
        return <LabsSection />;
      case "about":
        return (
          <AboutSection
            appVersion={snapshot.summary.appVersion}
            buildChannel={snapshot.summary.buildChannel}
            canCheckUpdate={Boolean(port.checkUpdate) && snapshot.summary.updateAvailable !== false}
            checkingUpdate={settings.updateChecking}
            updateResult={settings.updateResult}
            onCheckUpdate={() => void settings.checkUpdate()}
          />
        );
    }
  };

  return (
    <Dialog
      open={open}
      labelledBy="mp-settings-title"
      className="mp-settings-dialog"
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
                <button
                  key={cat}
                  type="button"
                  className={`mp-settings-nav-item ${active ? "mp-settings-nav-item--active" : ""}`}
                  aria-current={active ? "true" : undefined}
                  onClick={() => setActiveCategory(cat)}
                >
                  {t.categories[cat]}
                </button>
              );
            })}
          </nav>
        </aside>

        <section className="mp-settings-content-col" aria-label={t.categories[activeCategory]}>
          <header className="mp-settings-content-header">
            <h2 className="mp-settings-category-heading">{t.categories[activeCategory]}</h2>
            <button
              type="button"
              className="mp-detail-close mp-settings-close"
              aria-label={t.closeLabel}
              onClick={onClose}
            >
              <Icon name="x" size={18} />
            </button>
          </header>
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
  );
}
