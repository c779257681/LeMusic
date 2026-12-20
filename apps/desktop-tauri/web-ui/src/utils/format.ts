import type { AnalysisMethod, QualityTier } from "../types/core";

export function formatMs(ms: number): string {
  if (!ms || ms < 0 || !Number.isFinite(ms)) return "00:00";
  const totalSec = Math.floor(ms / 1000);
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  if (h > 0) {
    return `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  }
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function qualityLabel(tier: QualityTier | null): string {
  switch (tier) {
    case "hi_res":
      return "Hi-Res";
    case "dolby":
      return "Dolby";
    case "high192k":
      return "HQ";
    case "medium132k":
      return "标准";
    case "low64k":
      return "流畅";
    case "local":
      return "本地";
    default:
      return "HQ";
  }
}

export function methodLabel(method: AnalysisMethod | null): string {
  switch (method) {
    case "chapter":
      return "B站章节";
    case "description":
      return "简介时间轴";
    case "comment":
      return "评论空降";
    case "acoustic_ai":
      return "端侧AI识别";
    case "onnx_ai":
      return "ONNX AI";
    case "manual":
      return "手动微调";
    default:
      return "待识别";
  }
}

export interface ParsedLyricLine {
  time_ms: number;
  text: string;
}

export function parseLrcLines(raw: string | null): ParsedLyricLine[] {
  if (!raw) return [];
  const re = /\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]/g;
  const lines: ParsedLyricLine[] = [];
  for (const row of raw.split(/\r?\n/)) {
    const text = row.replace(re, "").trim();
    if (!text) continue;
    let m: RegExpExecArray | null;
    re.lastIndex = 0;
    let matched = false;
    while ((m = re.exec(row)) !== null) {
      matched = true;
      const min = parseInt(m[1], 10);
      const sec = parseInt(m[2], 10);
      const fracStr = m[3] || "0";
      const frac = parseInt(fracStr, 10) * (fracStr.length === 1 ? 100 : fracStr.length === 2 ? 10 : 1);
      lines.push({ time_ms: (min * 60 + sec) * 1000 + frac, text });
    }
    if (!matched) {
      lines.push({ time_ms: 0, text });
    }
  }
  return lines.sort((a, b) => a.time_ms - b.time_ms);
}
