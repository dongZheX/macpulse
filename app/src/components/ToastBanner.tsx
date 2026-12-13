import React, { useEffect, useState } from "react";
import { AlertTriangle, Check, Copy, X } from "lucide-react";

interface ToastBannerProps {
  message: string;
  onClose: () => void;
}

const ERROR_PATTERN =
  /(失败|错误|异常|无法|取消|禁止|权限|error|failed|cannot|refusing|permission|denied|unavailable|nscocoaerrordomain|afpaccessdenied)/i;

function isErrorLikeToast(msg: string): boolean {
  return ERROR_PATTERN.test(msg);
}

async function copyTextToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // Fall back to execCommand below for WKWebView edge cases.
  }

  try {
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.setAttribute("readonly", "");
    textarea.style.position = "fixed";
    textarea.style.top = "-9999px";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.focus();
    textarea.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

export const ToastBanner: React.FC<ToastBannerProps> = ({ message, onClose }) => {
  const [hovered, setHovered] = useState(false);
  const [copied, setCopied] = useState(false);

  const isError = isErrorLikeToast(message);
  const autoHideMs = isError || message.length > 90 ? 9000 : 3200;

  useEffect(() => {
    if (hovered) return;
    const timer = setTimeout(onClose, autoHideMs);
    return () => clearTimeout(timer);
  }, [hovered, autoHideMs, onClose]);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1600);
    return () => clearTimeout(timer);
  }, [copied]);

  const handleCopy = async () => {
    const ok = await copyTextToClipboard(message);
    if (ok) {
      setCopied(true);
    }
  };

  return (
    <div
      role={isError ? "alert" : "status"}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      className={`mp-toast fixed bottom-4 right-5 z-50 max-w-[min(640px,calc(100vw-2.5rem))] px-3.5 py-2.5 rounded-xl bg-slate-900/95 border text-xs text-slate-100 shadow-2xl backdrop-blur flex items-start gap-2.5 ${
        isError ? "border-rose-500/45" : "border-cyan-500/30"
      }`}
    >
      {isError && (
        <AlertTriangle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
      )}
      <div className="mp-selectable select-text cursor-text flex-1 min-w-0 max-h-44 overflow-y-auto break-words whitespace-pre-wrap leading-relaxed">
        {message}
      </div>
      <div className="flex items-center gap-1 shrink-0 -mr-1">
        <button
          type="button"
          onClick={handleCopy}
          title={copied ? "已复制到剪贴板" : "复制提示内容"}
          className={`inline-flex items-center gap-1 px-1.5 py-1 rounded-md text-[11px] transition cursor-pointer ${
            copied
              ? "bg-emerald-500/20 text-emerald-300"
              : "text-slate-300 hover:text-white hover:bg-white/[0.1]"
          }`}
        >
          {copied ? (
            <>
              <Check className="w-3.5 h-3.5" />
              <span>已复制</span>
            </>
          ) : (
            <Copy className="w-3.5 h-3.5" />
          )}
        </button>
        <button
          type="button"
          onClick={onClose}
          title="关闭提示"
          className="p-1 rounded-md text-slate-400 hover:text-white hover:bg-white/[0.1] transition cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
};
