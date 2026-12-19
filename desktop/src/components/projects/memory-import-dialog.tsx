"use client";

import { useMemo, useRef, useState } from "react";
import { useRouter } from "@/compat/navigation";
import { notify } from "@/components/operation-prompt";
import { CircleCheck, ClipboardPaste, FileText, Loader2, TriangleAlert, Upload, X } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import { MEMORY_CATEGORY, toneClass } from "@/lib/domain";
import { parsePastedSettingDoc } from "@/lib/memory-import/paste";
import { cn } from "@/lib/utils";

const ACCEPT = ".md,.markdown,.txt";

const KIND_LABEL: Record<string, string> = {
  "chapter-notes": "章节记录",
  "story-bible": "设定集",
  characters: "人物表",
  timeline: "时间线",
  "open-threads": "悬念台账",
  "style-guide": "文风指南",
  "continuation-outline": "续写大纲",
};

type FileResult = {
  fileName: string;
  kind: string | null;
  imported: number;
  skipped: number;
  knowledge: number;
  warnings: string[];
  error?: string;
};

type Summary = {
  files: FileResult[];
  totals: { imported: number; skipped: number; knowledge: number };
};

export function MemoryImportDialog({
  projectId,
  onImported,
  triggerVariant = "default",
}: {
  projectId: string;
  onImported: () => void;
  triggerVariant?: "default" | "outline";
}) {
  const router = useRouter();
  const inputRef = useRef<HTMLInputElement>(null);
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<"paste" | "file">("paste");
  const [pastedText, setPastedText] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [dragging, setDragging] = useState(false);
  const [importing, setImporting] = useState(false);
  const [summary, setSummary] = useState<Summary | null>(null);

  const parsedCards = useMemo(() => parsePastedSettingDoc(pastedText), [pastedText]);

  function reset() {
    setFiles([]);
    setPastedText("");
    setSummary(null);
    setDragging(false);
    if (inputRef.current) inputRef.current.value = "";
  }

  function addFiles(incoming: FileList | null) {
    if (!incoming || incoming.length === 0) return;
    setFiles((prev) => {
      const next = [...prev];
      for (const file of Array.from(incoming)) {
        if (!next.some((f) => f.name === file.name && f.size === file.size)) next.push(file);
      }
      return next;
    });
  }

  function removeAt(index: number) {
    setFiles((prev) => prev.filter((_, i) => i !== index));
  }

  async function runPasteImport() {
    if (parsedCards.length === 0) return;
    setImporting(true);
    try {
      let imported = 0;
      let skipped = 0;
      for (const card of parsedCards) {
        const res = await fetch(`/api/projects/${projectId}/memory`, {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            category: card.category,
            key: card.key,
            title: card.title,
            content: card.content,
            status: card.status,
            layer: "original",
          }),
        });
        if (res.ok) imported += 1;
        else skipped += 1;
      }
      if (imported > 0) {
        notify.success(`已直通导入 ${imported} 条核心记忆（零 Token），可直接前往续写创作`);
        onImported();
        router.refresh();
        setOpen(false);
        reset();
      } else {
        notify.warning(skipped > 0 ? "所有条目均未写入，请检查是否已存在同名设定" : "未识别到可导入内容");
      }
    } catch (err) {
      notify.error(err instanceof Error ? err.message : "粘贴导入失败");
    } finally {
      setImporting(false);
    }
  }

  async function runFileImport() {
    if (files.length === 0) return;
    setImporting(true);
    try {
      const form = new FormData();
      for (const file of files) form.append("files", file);
      const res = await fetch(`/api/projects/${projectId}/memory/import`, {
        method: "POST",
        body: form,
      });
      const data = (await res.json()) as { summary?: Summary; error?: string };
      if (!res.ok || !data.summary) throw new Error(data.error ?? "导入失败");
      setSummary(data.summary);
      const { imported, skipped, knowledge } = data.summary.totals;
      if (imported + knowledge > 0) {
        notify.success(`已导入 ${imported} 条记忆、${knowledge} 条人物认知`);
        onImported();
        router.refresh();
      } else {
        notify.info(skipped > 0 ? "没有新增条目：均已存在" : "没有可导入的条目");
      }
    } catch (err) {
      notify.error(err instanceof Error ? err.message : "导入失败");
    } finally {
      setImporting(false);
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) reset();
      }}
    >
      <DialogTrigger asChild>
        <Button variant={triggerVariant} size="sm">
          <ClipboardPaste className="size-4" aria-hidden />
          导入 / 粘贴设定文档
        </Button>
      </DialogTrigger>

      <DialogContent className="max-h-[90dvh] max-w-xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>导入 / 粘贴自带设定文档</DialogTitle>
          <DialogDescription>
            已有整理好的记忆笔记？直接粘贴或拖入 Markdown / TXT，跳过全书逐章 AI 分析，零 Token 直通核心记忆。
          </DialogDescription>
        </DialogHeader>

        <Tabs value={mode} onValueChange={(v) => setMode(v as "paste" | "file")} className="space-y-3">
          <TabsList className="grid w-full grid-cols-2">
            <TabsTrigger value="paste">直接粘贴设定</TabsTrigger>
            <TabsTrigger value="file">上传 .md / .txt 文件</TabsTrigger>
          </TabsList>

          <TabsContent value="paste" className="space-y-3">
            <Textarea
              rows={9}
              value={pastedText}
              disabled={importing}
              onChange={(e) => setPastedText(e.target.value)}
              placeholder={`支持按二级标题自动拆分，例如：\n## 人物档案\n- 主角名：性格、当前状态与随身物品\n\n## 世界与规则\n核心力量体系与不可打破的硬规则\n\n## 时间线\n关键剧情转折节点\n\n## 未解悬念\n- 伏笔名：尚未揭示的谜团\n\n## 文风指南\n第一人称口语化、克制留白、短句干脆`}
              className="text-xs leading-relaxed"
            />
            <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
              <span>识别模式：按标题自动拆入 5 大核心记忆（无标题则保存为主设定卡）</span>
              {parsedCards.length > 0 && (
                <Badge variant="secondary">将拆分为 {parsedCards.length} 条核心记忆</Badge>
              )}
            </div>
            {parsedCards.length > 0 && (
              <div className="max-h-32 space-y-1 overflow-y-auto rounded-md border bg-muted/30 p-2 text-xs">
                {parsedCards.map((c, idx) => (
                  <div key={idx} className="flex items-center gap-2 truncate">
                    <Badge variant="outline" className="shrink-0 text-[10px]">
                      {MEMORY_CATEGORY[c.category] ?? c.category}
                    </Badge>
                    <span className="truncate font-medium">{c.title}</span>
                  </div>
                ))}
              </div>
            )}
          </TabsContent>

          <TabsContent value="file" className="space-y-4">
            {summary ? (
              <div aria-live="polite" className="space-y-3">
                <p className="flex items-center gap-2 text-sm">
                  {summary.totals.imported + summary.totals.knowledge > 0 && (
                    <CircleCheck className="size-4 text-success" aria-hidden />
                  )}
                  导入 {summary.totals.imported} 条 · 跳过 {summary.totals.skipped} 条 · 新增人物认知{" "}
                  {summary.totals.knowledge} 条
                </p>
                <ul role="list" className="space-y-2">
                  {summary.files.map((file) => (
                    <li key={file.fileName} className="rounded-md border p-3 text-sm">
                      <div className="flex flex-wrap items-center gap-2">
                        <FileText className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                        <span className="font-medium break-all">{file.fileName}</span>
                        {file.kind ? (
                          <Badge variant="secondary" className="text-xs">
                            {KIND_LABEL[file.kind] ?? file.kind}
                          </Badge>
                        ) : (
                          <Badge variant="outline" className={cn("text-xs", toneClass("warning"))}>
                            未识别
                          </Badge>
                        )}
                      </div>
                      {file.error ? (
                        <p className="mt-1.5 flex items-start gap-1.5 text-xs text-destructive">
                          <TriangleAlert className="mt-0.5 size-3 shrink-0" aria-hidden />
                          {file.error}
                        </p>
                      ) : (
                        <p className="mt-1.5 text-xs text-muted-foreground">
                          导入 {file.imported} · 跳过 {file.skipped} · 认知 {file.knowledge}
                        </p>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            ) : (
              <>
                <div
                  role="button"
                  tabIndex={0}
                  onClick={() => inputRef.current?.click()}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      inputRef.current?.click();
                    }
                  }}
                  onDragOver={(e) => {
                    e.preventDefault();
                    setDragging(true);
                  }}
                  onDragLeave={() => setDragging(false)}
                  onDrop={(e) => {
                    e.preventDefault();
                    setDragging(false);
                    addFiles(e.dataTransfer.files);
                  }}
                  className={cn(
                    "flex cursor-pointer flex-col items-center gap-2 rounded-lg border border-dashed px-6 py-8 text-center transition-colors duration-200",
                    dragging ? "border-primary bg-accent/60" : "border-border hover:border-primary/50",
                    "focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                  )}
                >
                  <input
                    ref={inputRef}
                    type="file"
                    multiple
                    accept={ACCEPT}
                    className="hidden"
                    onChange={(e) => addFiles(e.target.files)}
                  />
                  <Upload className="size-7 text-muted-foreground" aria-hidden />
                  <div>
                    <p className="font-medium">点击选择或拖入记忆文件</p>
                    <p className="mt-1 text-sm text-muted-foreground">
                      支持 .md / .markdown / .txt，可一次选择多个
                    </p>
                  </div>
                </div>

                {files.length > 0 && (
                  <ul role="list" className="space-y-2">
                    {files.map((file, i) => (
                      <li
                        key={`${file.name}-${i}`}
                        className="flex items-center gap-3 rounded-md border p-2.5"
                      >
                        <FileText className="size-4 shrink-0 text-muted-foreground" aria-hidden />
                        <span className="min-w-0 flex-1 truncate text-sm">{file.name}</span>
                        <span className="shrink-0 font-mono text-xs text-muted-foreground tabular-nums">
                          {(file.size / 1024).toFixed(0)} KB
                        </span>
                        <Button
                          type="button"
                          variant="ghost"
                          size="icon"
                          className="size-8 shrink-0"
                          aria-label={`移除 ${file.name}`}
                          onClick={() => removeAt(i)}
                        >
                          <X className="size-4" />
                        </Button>
                      </li>
                    ))}
                  </ul>
                )}

                <Alert>
                  <AlertDescription className="text-xs">
                    按文件名或标题识别：章节记录、设定集、人物表、时间线、悬念台账、文风指南、续写大纲。重复导入不会产生重复条目。
                  </AlertDescription>
                </Alert>
              </>
            )}
          </TabsContent>
        </Tabs>

        <DialogFooter className="gap-2 sm:justify-end">
          {mode === "file" && summary ? (
            <>
              <Button type="button" variant="ghost" onClick={reset}>
                再次导入
              </Button>
              <Button type="button" onClick={() => setOpen(false)}>
                完成
              </Button>
            </>
          ) : (
            <>
              <Button
                type="button"
                variant="ghost"
                onClick={() => setOpen(false)}
                disabled={importing}
              >
                取消
              </Button>
              {mode === "paste" ? (
                <Button
                  type="button"
                  onClick={() => void runPasteImport()}
                  disabled={parsedCards.length === 0 || importing}
                >
                  {importing ? (
                    <Loader2 className="size-4 animate-spin" aria-hidden />
                  ) : (
                    <ClipboardPaste className="size-4" aria-hidden />
                  )}
                  {importing
                    ? "导入中…"
                    : parsedCards.length > 0
                      ? `一键导入 ${parsedCards.length} 条核心记忆`
                      : "一键导入核心记忆"}
                </Button>
              ) : (
                <Button
                  type="button"
                  onClick={() => void runFileImport()}
                  disabled={files.length === 0 || importing}
                >
                  {importing ? (
                    <Loader2 className="size-4 animate-spin" aria-hidden />
                  ) : (
                    <Upload className="size-4" aria-hidden />
                  )}
                  {importing ? "导入中…" : files.length > 0 ? `导入 ${files.length} 个文件` : "导入"}
                </Button>
              )}
            </>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
