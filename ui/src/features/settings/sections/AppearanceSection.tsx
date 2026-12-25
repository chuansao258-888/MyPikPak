import { useEffect, useState } from "react";
import defaultWallpaperImg, { BUILTIN_WALLPAPERS } from "../../../assets/wallpaper";
import { InlineNotice, Slider, WallpaperTile } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { KeyFeedback, LiveAppearance } from "../hooks/useSettings";
import type { PreferenceKey, SettingsValues } from "../state/types";
import { SettingRow } from "../components/SettingRow";

function useReducedTransparency(): boolean {
  const [reduced, setReduced] = useState(() => {
    if (typeof document !== "undefined" && document.documentElement.getAttribute("data-reduced-transparency") === "true") {
      return true;
    }
    return typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-reduced-transparency: reduce)").matches
      : false;
  });

  useEffect(() => {
    const mq = typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-reduced-transparency: reduce)")
      : null;
    const check = () => {
      const attr = document.documentElement.getAttribute("data-reduced-transparency") === "true";
      setReduced(attr || Boolean(mq?.matches));
    };
    check();
    mq?.addEventListener("change", check);
    const observer = new MutationObserver(check);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-reduced-transparency"] });
    return () => {
      mq?.removeEventListener("change", check);
      observer.disconnect();
    };
  }, []);

  return reduced;
}

export interface AppearanceSectionProps {
  values: SettingsValues;
  canPickWallpaper: boolean;
  savingKeys: Partial<Record<PreferenceKey, boolean>>;
  feedback: Partial<Record<PreferenceKey, KeyFeedback>>;
  onPreview: (patch: Partial<LiveAppearance>) => void;
  onUpdate: <K extends PreferenceKey>(key: K, value: SettingsValues[K]) => void;
  onPickWallpaper: () => void;
}

export function AppearanceSection({
  values,
  canPickWallpaper,
  savingKeys,
  feedback,
  onPreview,
  onUpdate,
  onPickWallpaper,
}: AppearanceSectionProps) {
  const t = zhCN.settings.appearance;
  const reducedTransparency = useReducedTransparency();
  const wallpaper = values["appearance.wallpaper"];
  const isCustom = wallpaper.kind === "custom";
  const wallpaperFeedback = feedback["appearance.wallpaper"];
  // LC-37: an instant setting keeps its control enabled, so the focus stays; a second choice waits for the first.
  const chooseWallpaper = (choose: () => void) => { if (!savingKeys["appearance.wallpaper"]) choose(); };

  return (
    <div className="mp-settings-section">
      <h3 className="mp-settings-group-title">{t.sectionWallpaper}</h3>
      <div className="mp-wallpaper-grid" role="group" aria-label={t.sectionWallpaper}>
        <WallpaperTile
          label={t.wallpaperDefault}
          previewSrc={defaultWallpaperImg}
          selected={wallpaper.kind === "default"}
          onSelect={() => chooseWallpaper(() => onUpdate("appearance.wallpaper", { kind: "default" }))}
        />
        {BUILTIN_WALLPAPERS.map((preset) => (
          <WallpaperTile
            key={preset.id}
            label={t.wallpaperBuiltins[preset.id] ?? preset.id}
            previewSrc={preset.src}
            selected={wallpaper.kind === "builtin" && wallpaper.id === preset.id}
            onSelect={() => chooseWallpaper(() => onUpdate("appearance.wallpaper", { kind: "builtin", id: preset.id }))}
          />
        ))}
        {canPickWallpaper ? (
          <WallpaperTile
            label={isCustom ? wallpaper.displayName : t.wallpaperCustom}
            previewSrc={isCustom ? wallpaper.previewUrl : undefined}
            isCustomAction={!isCustom}
            selected={isCustom}
            onSelect={() => chooseWallpaper(onPickWallpaper)}
          />
        ) : null}
      </div>
      {wallpaperFeedback && wallpaperFeedback.kind !== "saved" ? (
        <InlineNotice
          size="sm"
          className="mp-setting-notice mp-setting-status--error"
          tone="error"
          message={wallpaperFeedback.message}
        />
      ) : null}

      <h3 className="mp-settings-group-title">{t.sectionEffects}</h3>
      <SettingRow
        title={t.blurTitle}
        description={t.blurDesc}
        saving={savingKeys["appearance.blur"]}
        feedback={feedback["appearance.blur"]}
        control={(labelId) => (
          <div className="mp-slider-control">
            <Slider
              labelledBy={labelId}
              min={0}
              max={24}
              step={1}
              value={values["appearance.blur"]}
              valueText={t.blurValue(values["appearance.blur"])}
              busy={Boolean(savingKeys["appearance.blur"])}
              onChange={(blur) => onPreview({ blur })}
              onCommit={(blur) => onUpdate("appearance.blur", blur)}
            />
            <span className="mp-slider-value">{t.blurValue(values["appearance.blur"])}</span>
          </div>
        )}
      />
      <SettingRow
        title={t.brightnessTitle}
        description={t.brightnessDesc}
        saving={savingKeys["appearance.brightness"]}
        feedback={feedback["appearance.brightness"]}
        control={(labelId) => (
          <div className="mp-slider-control">
            <Slider
              labelledBy={labelId}
              min={60}
              max={120}
              step={5}
              value={values["appearance.brightness"]}
              valueText={t.brightnessValue(values["appearance.brightness"])}
              busy={Boolean(savingKeys["appearance.brightness"])}
              onChange={(brightness) => onPreview({ brightness })}
              onCommit={(brightness) => onUpdate("appearance.brightness", brightness)}
            />
            <span className="mp-slider-value">{t.brightnessValue(values["appearance.brightness"])}</span>
          </div>
        )}
      />
      <SettingRow
        title={t.sidebarBlurTitle}
        description={t.sidebarBlurDesc}
        saving={savingKeys["appearance.sidebar_blur"]}
        feedback={feedback["appearance.sidebar_blur"]}
        control={(labelId) => (
          <div className="mp-slider-control">
            <Slider
              labelledBy={labelId}
              min={0}
              max={40}
              step={1}
              value={values["appearance.sidebar_blur"]}
              valueText={t.sidebarBlurValue(values["appearance.sidebar_blur"])}
              busy={Boolean(savingKeys["appearance.sidebar_blur"])}
              onChange={(sidebarBlur) => onPreview({ sidebarBlur })}
              onCommit={(sidebarBlur) => onUpdate("appearance.sidebar_blur", sidebarBlur)}
            />
            <span className="mp-slider-value">{t.sidebarBlurValue(values["appearance.sidebar_blur"])}</span>
          </div>
        )}
      />
      <SettingRow
        title={t.transparencyTitle}
        description={t.transparencyDesc}
        saving={savingKeys["appearance.transparency"]}
        feedback={feedback["appearance.transparency"]}
        persistentNotice={reducedTransparency ? { tone: "info", message: t.transparencyReducedNotice } : undefined}
        control={(labelId) => (
          <div className="mp-slider-control">
            <Slider
              labelledBy={labelId}
              min={0}
              max={100}
              step={1}
              disabled={reducedTransparency}
              value={values["appearance.transparency"]}
              valueText={t.transparencyValue(values["appearance.transparency"])}
              busy={Boolean(savingKeys["appearance.transparency"])}
              onChange={(transparency) => onPreview({ transparency })}
              onCommit={(transparency) => onUpdate("appearance.transparency", transparency)}
            />
            <span className="mp-slider-value">{t.transparencyValue(values["appearance.transparency"])}</span>
          </div>
        )}
      />
    </div>
  );
}
