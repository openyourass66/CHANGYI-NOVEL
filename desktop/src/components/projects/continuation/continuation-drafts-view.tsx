"use client";

import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  ArrowDownUp,
  Download,
  FileText,
  MoreHorizontal,
  Pencil,
  Play,
  RotateCcw,
  Search,
  Sparkles,
} from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import type {
  ContinuityIssueView,
  ContinuationPlanView,
  DraftChapterView,
} from "@/lib/continuation-view";
import { cn } from "@/lib/utils";

export function ContinuationDraftsView({
  projectId,
  projectName,
  plan,
  drafts,
  issues,
  loading,
  error,
  disabled,
  focusDraftId,
  onClearFocusDraft,
  onRegenerateDraft,
  onGenerateMissingDrafts,
  onStartAutoContinue,
  onJumpToReview,
  onDraftUpdated,
  onExportText,
}: {
  projectId: string;
  projectName: string;
  plan: ContinuationPlanView;
  drafts: DraftChapterView[];
  issues: ContinuityIssueView[];
  loading: boolean;
  error: string | null;
  disabled: boolean;
  focusDraftId: string | null;
  onClearFocusDraft: () => void;
  onRegenerateDraft: (draft: DraftChapterView) => void;
  onGenerateMissingDrafts: () => void;
  onStartAutoContinue: () => void;
  onJumpToReview: (draftId: string) => void;
  onDraftUpdated: (draft: DraftChapterView) => void;
  onExportText?: (fileName: string, text: string) => Promise<void>;
}) {
  const [selectedId, setSelectedId] = useState<string | null>(() => drafts[0]?.id ?? null);
  const [editing, setEditing] = useState(false);
  const [editTitle, setEditTitle] = useState("");
  const [editContent, setEditContent] = useState("");
  const [saving, setSaving] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [newestFirst, setNewestFirst] = useState(false);
  const [onlyErrors, setOnlyErrors] = useState(false);

  useEffect(() => {
    if (focusDraftId && drafts.some((d) => d.id === focusDraftId)) {
      setSelectedId(focusDraftId);
      setEditing(false);
      onClearFocusDraft();
      return;
    }
    if (!selectedId || !drafts.some((d) => d.id === selectedId)) {
      setSelectedId(drafts[0]?.id ?? null);
      setEditing(false);
    }
  }, [drafts, focusDraftId, onClearFocusDraft, selectedId]);

  const activeDraft = useMemo(
    () => drafts.find((d) => d.id === selectedId) ?? drafts[0] ?? null,
    [drafts, selectedId],
  );

  // 只对严重矛盾（error）打红点提示，避免轻微 warning 铺满整列目录
  const errorIssuesByDraft = useMemo(() => {
    const map = new Map<string, ContinuityIssueView[]>();
    for (const issue of issues) {
      if (
        !issue.draftId ||
        issue.severity !== "error" ||
        issue.status === "resolved" ||
        issue.status === "ignored"
      ) {
        continue;
      }
      const list = map.get(issue.draftId) ?? [];
      list.push(issue);
      map.set(issue.draftId, list);
    }
    return map;
  }, [issues]);

  const totalWords = useMemo(
    () => drafts.reduce((sum, d) => sum + d.content.replace(/\s+/g, "").length, 0),
    [drafts],
  );

  const writtenIndices = useMemo(() => new Set(drafts.map((d) => d.index)), [drafts]);
  const pendingOutline = useMemo(
    () => plan.outline.filter((item) => !writtenIndices.has(item.index)),
    [plan.outline, writtenIndices],
  );

  const activeErrors = activeDraft ? errorIssuesByDraft.get(activeDraft.id) ?? [] : [];

  const filteredDrafts = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const list = drafts.filter((d) => {
      if (onlyErrors && (errorIssuesByDraft.get(d.id)?.length ?? 0) === 0) return false;
      if (!q) return true;
      const chapNum = String(d.chapterNumber ?? d.index);
      return (
        chapNum.includes(q) ||
        `第${chapNum}章`.includes(q) ||
        (d.title ?? "").toLowerCase().includes(q)
      );
    });
    return newestFirst ? [...list].reverse() : list;
  }, [drafts, errorIssuesByDraft, newestFirst, onlyErrors, searchQuery]);

  const filteredPending = useMemo(() => {
    if (onlyErrors) return [];
    const q = searchQuery.trim().toLowerCase();
    const list = pendingOutline.filter((item) => {
      if (!q) return true;
      const chapNum = String(item.chapterNumber ?? item.index);
      return (
        chapNum.includes(q) ||
        `第${chapNum}章`.includes(q) ||
        item.title.toLowerCase().includes(q)
      );
    });
    return newestFirst ? [...list].reverse() : list;
  }, [newestFirst, onlyErrors, pendingOutline, searchQuery]);

  function enterEdit(draft: DraftChapterView) {
    setEditTitle(draft.title ?? "");
    setEditContent(draft.content);
    setEditing(true);
  }

  async function saveEdit() {
    if (!activeDraft) return;
    setSaving(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/drafts/${activeDraft.id}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ title: editTitle.trim(), content: editContent }),
      });
      const data = (await res.json()) as { draft?: DraftChapterView; error?: string };
      if (!res.ok || !data.draft) throw new Error(data.error ?? "保存正文失败");
      onDraftUpdated(data.draft);
      setEditing(false);
      notify.success(`已保存第 ${data.draft.chapterNumber ?? data.draft.index} 章正文`);
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "保存正文失败");
    } finally {
      setSaving(false);
    }
  }

  async function handleExport() {
    if (!onExportText || drafts.length === 0) return;
    const body = drafts
      .map((d) => `第 ${d.chapterNumber ?? d.index} 章 ${d.title}\n\n${d.content.trim()}`)
      .join("\n\n\n");
    try {
      await onExportText(`${projectName}-${plan.direction}.txt`, body);
      notify.success("已导出本方向正文 TXT");
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "导出失败");
    }
  }

  if (error) {
    return (
      <div className="rounded-xl border bg-card p-6 text-sm text-destructive" role="alert">
        草稿加载失败：{error}
      </div>
    );
  }

  if (loading && drafts.length === 0) {
    return (
      <div className="rounded-xl border bg-card p-8 text-center text-sm text-muted-foreground">
        正在加载本方向草稿…
      </div>
    );
  }

  if (drafts.length === 0) {
    return (
      <div className="flex flex-col items-center justify-center gap-3 rounded-xl border border-dashed bg-card px-6 py-12 text-center">
        <FileText className="size-8 text-muted-foreground/60" />
        <div className="space-y-1">
          <h2 className="text-base font-medium">当前方向还没有正文草稿</h2>
          <p className="max-w-md text-xs text-muted-foreground">
            {plan.outline.length > 0
              ? `已有 ${plan.outline.length} 章章纲，可直接补写正文或启动自动续写。`
              : "点击「开始自动续写」，系统将自动排章纲、写正文并沉淀记忆。"}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2 pt-1">
          <Button size="sm" disabled={disabled} onClick={onStartAutoContinue}>
            <Play className="size-3.5" />
            开始自动续写
          </Button>
          {plan.outline.length > 0 && (
            <Button variant="outline" size="sm" disabled={disabled} onClick={onGenerateMissingDrafts}>
              <Sparkles className="size-3.5" />
              仅生成章纲对应正文（{plan.outline.length} 章）
            </Button>
          )}
        </div>
      </div>
    );
  }

  return (
    <div className="grid min-h-0 flex-1 grid-cols-1 gap-4 lg:grid-cols-12">
      {/* Left Clean Chapter List */}
      <aside className="flex min-h-0 flex-col rounded-xl border bg-card p-3 lg:col-span-3">
        <div className="mb-2 flex shrink-0 items-center justify-between border-b px-1 pb-2 text-xs text-muted-foreground">
          <span className="font-medium">
            章节目录（{drafts.length}）
          </span>
          <span className="font-mono tabular-nums">{totalWords.toLocaleString()} 字</span>
        </div>

        {/* Compact Search & Sort Bar */}
        <div className="mb-2 flex shrink-0 items-center gap-1.5">
          <div className="relative min-w-0 flex-1">
            <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="搜章号或标题…"
              aria-label="搜索章节目录"
              className="h-7 pl-7 pr-2 text-xs"
            />
          </div>
          <Button
            type="button"
            variant={newestFirst ? "secondary" : "outline"}
            size="sm"
            className="h-7 shrink-0 gap-1 px-2 text-[11px]"
            title={newestFirst ? "当前：最新在前，点击切换正序" : "当前：正序，点击最新在前"}
            onClick={() => setNewestFirst((v) => !v)}
          >
            <ArrowDownUp className="size-3" />
            {newestFirst ? "最新" : "正序"}
          </Button>
          {errorIssuesByDraft.size > 0 && (
            <Button
              type="button"
              variant={onlyErrors ? "destructive" : "outline"}
              size="sm"
              className="h-7 shrink-0 px-2 text-[11px]"
              title="仅显示有严重矛盾的章节"
              onClick={() => setOnlyErrors((v) => !v)}
            >
              矛盾 {errorIssuesByDraft.size}
            </Button>
          )}
        </div>

        <div className="max-h-64 min-h-0 flex-1 space-y-0.5 overflow-y-auto pr-0.5 lg:max-h-none">
          {newestFirst &&
            filteredPending.map((item) => (
              <div
                key={`pending-${item.index}`}
                className="flex items-center justify-between gap-2 rounded-md px-2.5 py-2 text-xs text-muted-foreground/55"
              >
                <span className="truncate">
                  第 {item.chapterNumber ?? item.index} 章 · {item.title}
                </span>
                <span className="shrink-0 text-[11px]">待写</span>
              </div>
            ))}

          {filteredDrafts.map((draft) => {
            const words = draft.content.replace(/\s+/g, "").length;
            const hasErr = (errorIssuesByDraft.get(draft.id)?.length ?? 0) > 0;
            const isSelected = activeDraft?.id === draft.id;
            return (
              <button
                key={draft.id}
                type="button"
                onClick={() => {
                  setSelectedId(draft.id);
                  setEditing(false);
                }}
                className={cn(
                  "flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-2 text-left text-xs transition-colors",
                  isSelected
                    ? "bg-accent font-semibold text-accent-foreground"
                    : "text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                )}
              >
                <span className="truncate">
                  第 {draft.chapterNumber ?? draft.index} 章 · {draft.title || "（无标题）"}
                </span>
                {hasErr ? (
                  <span
                    className="size-2 shrink-0 rounded-full bg-destructive"
                    title="有严重事实矛盾"
                  />
                ) : (
                  <span className="shrink-0 font-mono text-[11px] opacity-60 tabular-nums">
                    {words}
                  </span>
                )}
              </button>
            );
          })}

          {!newestFirst &&
            filteredPending.map((item) => (
              <div
                key={`pending-${item.index}`}
                className="flex items-center justify-between gap-2 rounded-md px-2.5 py-2 text-xs text-muted-foreground/55"
              >
                <span className="truncate">
                  第 {item.chapterNumber ?? item.index} 章 · {item.title}
                </span>
                <span className="shrink-0 text-[11px]">待写</span>
              </div>
            ))}

          {filteredDrafts.length === 0 && filteredPending.length === 0 && (
            <p className="py-6 text-center text-xs text-muted-foreground">
              未找到匹配章节
            </p>
          )}
        </div>

        {pendingOutline.length > 0 && (
          <div className="mt-2 shrink-0 border-t pt-2">
            <Button
              variant="outline"
              size="sm"
              className="w-full text-xs"
              disabled={disabled}
              onClick={onGenerateMissingDrafts}
            >
              <Sparkles className="size-3.5" />
              补写剩余 {pendingOutline.length} 章
            </Button>
          </div>
        )}
      </aside>

      {/* Right Distraction-Free Reading & Editing Surface */}
      {activeDraft && (
        <div className="flex min-h-0 flex-col overflow-hidden rounded-xl border bg-card lg:col-span-9">
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-5 py-3">
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-base font-semibold">
                  第 {activeDraft.chapterNumber ?? activeDraft.index} 章 ·{" "}
                  {activeDraft.title || "（无标题）"}
                </h2>
                {activeErrors.length > 0 && (
                  <button
                    type="button"
                    onClick={() => onJumpToReview(activeDraft.id)}
                    className="inline-flex items-center gap-1 rounded-full bg-destructive/10 px-2 py-0.5 text-xs text-destructive hover:bg-destructive/15"
                  >
                    <AlertTriangle className="size-3" />
                    {activeErrors.length} 处严重矛盾
                  </button>
                )}
              </div>
              <p className="mt-0.5 text-xs text-muted-foreground">
                {activeDraft.content.replace(/\s+/g, "").length.toLocaleString()} 字 · v
                {activeDraft.version}
              </p>
            </div>

            <div className="flex items-center gap-1.5">
              <Button
                variant="secondary"
                size="sm"
                className="text-xs"
                disabled={saving}
                onClick={() => {
                  if (editing) setEditing(false);
                  else enterEdit(activeDraft);
                }}
              >
                <Pencil className="size-3.5" />
                {editing ? "返回阅读" : "编辑正文"}
              </Button>
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button variant="ghost" size="icon-sm" aria-label="本章更多操作">
                    <MoreHorizontal className="size-4" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="end">
                  <DropdownMenuItem
                    disabled={disabled || editing}
                    onSelect={() => onRegenerateDraft(activeDraft)}
                  >
                    <RotateCcw className="size-4" />
                    重新生成本章
                  </DropdownMenuItem>
                  {onExportText && (
                    <DropdownMenuItem onSelect={() => void handleExport()}>
                      <Download className="size-4" />
                      导出本方向 TXT
                    </DropdownMenuItem>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
          </div>

          <div className="min-h-0 flex-1 overflow-y-auto p-5 sm:p-7">
            {editing ? (
              <div className="mx-auto max-w-3xl space-y-3">
                <input
                  type="text"
                  value={editTitle}
                  onChange={(e) => setEditTitle(e.target.value)}
                  disabled={saving}
                  aria-label="章节标题"
                  className="w-full rounded-md border bg-background px-3 py-2 text-sm font-medium focus:ring-2 focus:ring-ring focus:outline-none"
                />
                <Textarea
                  rows={18}
                  value={editContent}
                  disabled={saving}
                  onChange={(e) => setEditContent(e.target.value)}
                  aria-label="章节正文"
                  className="font-serif text-sm leading-7"
                />
                <div className="flex justify-end gap-2">
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={saving}
                    onClick={() => setEditing(false)}
                  >
                    取消
                  </Button>
                  <Button size="sm" disabled={saving} onClick={() => void saveEdit()}>
                    {saving ? "保存中…" : "保存修改"}
                  </Button>
                </div>
              </div>
            ) : (
              <article className="mx-auto max-w-3xl space-y-4 font-serif text-sm leading-8 tracking-wide text-foreground sm:text-base">
                {activeDraft.content
                  .split(/\n+/)
                  .map((p) => p.trim())
                  .filter(Boolean)
                  .map((paragraph, idx) => (
                    <p key={idx} className="indent-8">
                      {paragraph}
                    </p>
                  ))}
              </article>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
