export type ThemeId = "obsidian" | "light" | "emerald" | "nord" | "amber";

export interface ThemeDef {
  id: ThemeId;
  name: string;
  subtitle: string;
  isLight?: boolean;
  swatches: [string, string, string];
}

export const THEMES: ThemeDef[] = [
  {
    id: "obsidian",
    name: "极夜深蓝",
    subtitle: "Obsidian Dark",
    swatches: ["#0b0e14", "#151b26", "#22d3ee"],
  },
  {
    id: "light",
    name: "macOS 浅色",
    subtitle: "Pure Light",
    isLight: true,
    swatches: ["#f4f6f9", "#ffffff", "#0284c7"],
  },
  {
    id: "nord",
    name: "北欧冷灰",
    subtitle: "Nordic Frost",
    swatches: ["#1f2530", "#293140", "#88c0d0"],
  },
  {
    id: "emerald",
    name: "终端翡翠",
    subtitle: "Hacker Matrix",
    swatches: ["#070d0b", "#0e1915", "#10b981"],
  },
  {
    id: "amber",
    name: "暖棕琥珀",
    subtitle: "Studio Warm",
    swatches: ["#14110e", "#1e1914", "#f59e0b"],
  },
];

const STORAGE_KEY = "macpulse_theme";

export function loadSavedTheme(): ThemeId {
  try {
    const raw = localStorage.getItem(STORAGE_KEY) as ThemeId | null;
    if (raw && THEMES.some((t) => t.id === raw)) return raw;
  } catch {
    // ignore
  }
  return "obsidian";
}

export function applyTheme(id: ThemeId) {
  const root = document.documentElement;
  root.setAttribute("data-theme", id);
  const def = THEMES.find((t) => t.id === id);
  if (def?.isLight) {
    root.classList.remove("dark");
  } else {
    root.classList.add("dark");
  }
  try {
    localStorage.setItem(STORAGE_KEY, id);
  } catch {
    // ignore
  }
}
