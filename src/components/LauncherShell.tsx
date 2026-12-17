import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { ChevronLeft, ChevronDown, FolderOpen, FolderPlus, Languages, Menu, Moon, RefreshCw, Sun, X } from "lucide-react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { DICT, LANGUAGE_LABELS, detectLanguageFromLocale } from "../i18n";
import { launcherCopy } from "../i18n/launcher";
import type { GameInstance, Language, LauncherData } from "../types";
import { BrandMark } from "./ui";

export interface LauncherLink {
  id: string;
  label: string;
  icon: ReactNode;
  detail?: string;
  badge?: number;
  alertTone?: "danger" | "warn";
  alertLabel?: string;
  group: "game" | "extras" | "system" | "plugins";
  availableWithoutGame?: boolean;
}

export function LauncherDialog({title, closeLabel, onClose, children, wide = false, busy = false}: {
  title: string;
  closeLabel: string;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
  busy?: boolean;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    return () => dialog.close();
  }, []);
  return (
    <dialog ref={ref} aria-labelledby={id} className={"desk-dialog" + (wide ? " is-wide" : "")}
      onCancel={e => { e.preventDefault(); if (!busy) onClose(); }}
      onClick={e => {
        if (busy || e.target !== ref.current) return;
        const box = ref.current.getBoundingClientRect();
        if (e.clientX < box.left || e.clientX > box.right || e.clientY < box.top || e.clientY > box.bottom) onClose();
      }}>
      <div className="dialog-header">
        <h2 id={id}>{title}</h2>
        <button type="button" className="desk-icon" aria-label={closeLabel} title={closeLabel} onClick={onClose} disabled={busy}><X/></button>
      </div>
      <div className="dialog-body">{children}</div>
    </dialog>
  );
}

interface Props {
  children: ReactNode;
  data: LauncherData | null;
  instance: GameInstance | null;
  language: Language;
  sysLocale: string;
  theme: "dark" | "light";
  tab: string;
  scanning: boolean;
  version: string;
  updaterBusy: boolean;
  running: boolean;
  links: LauncherLink[];
  onNavigate: (id: string) => void;
  onSwitch: (id: string) => Promise<void>;
  onToggleTheme: () => void;
  onChangeLanguage: (language: string) => Promise<void>;
  onRescan: () => void;
  onAdd: () => void;
  notify: (message: string, error?: boolean) => void;
}

export function LauncherShell({
  data, instance, language, theme, sysLocale, tab, scanning, running, links, version, updaterBusy, onNavigate, onSwitch,
  onToggleTheme, onChangeLanguage, onRescan, onAdd, notify, children,
}: Props) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [switching, setSwitching] = useState(false);
  const t = DICT[language];
  const c = launcherCopy[language];
  const systemLanguage = detectLanguageFromLocale(sysLocale);
  const themeLabel = theme === "light" ? t.app.themeDark : t.app.themeLight;
  const page = useRef<HTMLElement>(null);
  useEffect(() => {
    document.documentElement.lang = language === "zh" ? "zh-CN" : language;
  }, [language]);
  useEffect(() => {
    if (page.current) page.current.scrollTop = 0;
  }, [tab, instance?.id]);

  const brand = (
    <div className="rail-brand">
      <BrandMark size={34}/>
      <span>Raja<span>Launcher</span></span>
    </div>
  );
  const preferences = (
    <div className="rail-prefs">
      <label className="rail-lang" title={c.language}>
        <Languages size={16} aria-hidden="true"/>
        <select aria-label={c.language} value={data?.language ?? "auto"} disabled={!data || updaterBusy}
          onChange={e => onChangeLanguage(e.target.value).catch(error => notify(String(error), true))}>
          <option value="auto">{t.app.languageAuto} ({LANGUAGE_LABELS[systemLanguage]})</option>
          {(["zh", "ja", "en"] as const).map(l => <option key={l} value={l}>{LANGUAGE_LABELS[l]}</option>)}
        </select>
        <span>{LANGUAGE_LABELS[language]}</span>
        <ChevronDown size={14} aria-hidden="true"/>
      </label>
      <button className="desk-icon" aria-label={themeLabel} title={themeLabel} onClick={onToggleTheme}>
        {theme === "light" ? <Moon/> : <Sun/>}
      </button>
    </div>
  );
  const rail = (
    <>
      {brand}
      <nav className="rail-nav" aria-label={c.menu}>
        {(["game", "extras", "plugins", "system"] as const).map(group => {
          const items = links.filter(item => item.group === group);
          if (!items.length) return null;
          return <section key={group}>
            <div className="rail-heading">{group === "plugins" ? t.nav.pluginsSection : c[group]}</div>
            {items.map(item => (
              <button key={item.id} type="button" title={item.detail || item.label}
                className="rail-link" data-dest={item.id} aria-current={tab === item.id ? "page" : undefined}
                disabled={(!instance && !item.availableWithoutGame) || (updaterBusy && item.id !== "updates")}
                onClick={() => { setMenuOpen(false); onNavigate(item.id); }}>
                {item.icon}
                <span>{item.label}</span>
                {item.id === "play" && running && <i className="rail-running" title={t.app.running} aria-label={t.app.running}/>}
                {item.alertTone && (
                  <span className={`rail-alert is-${item.alertTone}`} title={item.alertLabel} aria-label={item.alertLabel} role="status">!</span>
                )}
                {item.badge != null && item.badge > 0 && <b>{item.badge}</b>}
              </button>
            ))}
          </section>;
        })}
      </nav>
      <div className="rail-foot">
        {preferences}
        <div className="rail-build">RajaLauncher <span>v{version}</span></div>
      </div>
    </>
  );
  return (
    <div className={"launcher-shell select-none" + (instance ? "" : " is-setup")} data-view={tab}>
      <aside className="desk-rail">{rail}</aside>
      {instance && menuOpen && (
        <LauncherDialog title={c.menu} onClose={() => setMenuOpen(false)} closeLabel={c.close}>
          <div className="mobile-rail">{rail}</div>
        </LauncherDialog>
      )}
      <div className="desk-workspace">
        <header className="desk-head">
          <button className="desk-icon desk-menu" aria-label={c.menu} onClick={() => setMenuOpen(true)}><Menu/></button>
          {instance && data ? (
            <>
              <label className="installation-select" title={instance.gameDir}>
                <FolderOpen size={18} aria-hidden="true"/>
                <select aria-label={c.directory} disabled={switching || updaterBusy} value={instance.id}
                  onChange={async e => {
                    setSwitching(true);
                    try { await onSwitch(e.target.value); }
                    catch (error) { notify(String(error), true); }
                    finally { setSwitching(false); }
                  }}>
                  {data.instances.map(entry => <option key={entry.id} value={entry.id}>{entry.name}</option>)}
                </select>
                <span>{instance.name}</span>
                <ChevronDown size={15} aria-hidden="true"/>
              </label>
              <button type="button" className="installation-path" title={c.viewFile + "  " + instance.gameDir}
                aria-label={c.viewFile + " " + instance.gameDir}
                onClick={() => revealItemInDir(instance.gameDir).catch(error => notify(String(error), true))}>
                {instance.gameDir}
              </button>
              <div className="desk-head-actions">
                <button type="button" className="desk-icon" disabled={scanning || updaterBusy} onClick={onRescan}
                  title={t.app.rescan} aria-label={t.app.rescan} aria-busy={scanning}>
                  <RefreshCw className={scanning ? "animate-spin" : ""}/>
                </button>
                <button type="button" className="desk-add" onClick={onAdd} disabled={updaterBusy} title={t.app.addInstance} aria-label={c.add}>
                  <FolderPlus size={16}/><span>{c.add}</span>
                </button>
              </div>
            </>
          ) : (
            <>
              {tab === "updates" ? (
                <button className="desk-add" type="button" disabled={updaterBusy} aria-label={c.home} onClick={() => onNavigate("play")}>
                  <ChevronLeft size={16}/><span>{c.home}</span>
                </button>
              ) : brand}
              {preferences}
            </>
          )}
        </header>
        <main ref={page} className="desk-main">{children}</main>
      </div>
    </div>
  );
}
