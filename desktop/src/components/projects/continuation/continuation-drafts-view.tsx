"use client";

import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Download,
  FileText,
  Pencil,
  Play,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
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
  coreMemoryFirst,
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
  coreMemoryFirst: boolean;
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

  const openIssuesByDraft = useMemo(() => {
    const map = new Map<string, ContinuityIssueView[]>();
    for (const issue of issues) {
      if (!issue.draftId || issue.status === "resolved" || issue.status === "ignored") continue;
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

  const activeIssues = activeDraft ? openIssuesByDraft.get(activeDraft.id) ?? [] : [];
  const activeErrorCount = activeIssues.filter((i) => i.severity === "error").length;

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
              ? `本方向已有 ${plan.outline.length} 章章纲，点击「生成缺失草稿」或「开始自动续写」即可开始出稿。`
              : "点击「开始自动续写」，系统将自动按每轮 4–6 章排章纲、写正文、批量审查并沉淀记忆。"}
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
    <div className="grid grid-cols-1 gap-4 lg:grid-cols-12">
      {/* Left Chapter Directory */}
      <aside className="flex flex-col justify-between space-y-3 rounded-xl border bg-card p-3 lg:col-span-3">
        <div className="space-y-2">
          <div className="flex items-center justify-between border-b px-1 pb-2 text-xs">
            <span className="font-semibold text-muted-foreground">
              本方向章节（{drafts.length}/{Math.max(drafts.length, plan.outline.length)}）
            </span>
            <span className="font-mono text-muted-foreground tabular-nums">
              {totalWords.toLocaleString()} 字
            </span>
          </div>

          <div className="max-h-[54vh] space-y-1 overflow-y-auto pr-0.5">
            {drafts.map((draft) => {
              const words = draft.content.replace(/\s+/g, "").length;
              const dIssues = openIssuesByDraft.get(draft.id) ?? [];
              const hasErr = dIssues.some((i) => i.severity === "error");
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
                    "flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-left text-xs transition-colors",
                    isSelected
                      ? "bg-accent font-semibold text-accent-foreground"
                      : "text-muted-foreground hover:bg-accent/50 hover:text-foreground",
                  )}
                >
                  <span className="truncate">
                    第 {draft.chapterNumber ?? draft.index} 章 · {draft.title || "（无标题）"}
                  </span>
                  {dIssues.length > 0 ? (
                    <span
                      className={cn(
                        "size-2 shrink-0 rounded-full",
                        hasErr ? "bg-destructive" : "bg-warning",
                      )}
                      title={`有 ${dIssues.length} 处待处理审查问题`}
                    />
                  ) : (
                    <span className="shrink-0 font-mono text-[11px] opacity-70 tabular-nums">
                      {words}字
                    </span>
                  )}
                </button>
              );
            })}

            {pendingOutline.map((item) => (
              <div
                key={`pending-${item.index}`}
                className="flex items-center justify-between gap-2 rounded-lg px-2.5 py-2 text-xs text-muted-foreground/60"
              >
                <span className="truncate">
                  第 {item.chapterNumber ?? item.index} 章 · {item.title}
                </span>
                <span className="shrink-0 text-[11px]">待写</span>
              </div>
            ))}
          </div>
        </div>

        <div className="space-y-2 border-t pt-2.5">
          {pendingOutline.length > 0 && (
            <Button
              variant="outline"
              size="sm"
              className="w-full text-xs"
              disabled={disabled}
              onClick={onGenerateMissingDrafts}
            >
              <Sparkles className="size-3.5" />
              补写剩余 {pendingOutline.length} 章正文
            </Button>
          )}
          {onExportText && (
            <Button
              variant="ghost"
              size="sm"
              className="w-full text-xs text-muted-foreground"
              onClick={() => void handleExport()}
            >
              <Download className="size-3.5" />
              导出本方向 TXT
            </Button>
          )}
          {coreMemoryFirst && (
            <div className="rounded-lg bg-secondary/60 p-2.5 text-[11px] leading-relaxed text-muted-foreground">
              <div className="font-medium text-foreground">恒定上下文窗口已启用</div>
              <div>每章约 8k–12k 字高纯度输入（红线 + 文风 + 核心记忆 + 卷摘要 + 近 1–2 章），长篇不涨 Token。</div>
            </div>
          )}
        </div>
      </aside>

      {/* Right Reading & Editing Surface */}
      {activeDraft && (
        <div className="flex flex-col rounded-xl border bg-card lg:col-span-9">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b px-5 py-3.5">
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-base font-semibold">
                  第 {activeDraft.chapterNumber ?? activeDraft.index} 章 ·{" "}
                  {activeDraft.title || "（无标题）"}
                </h2>
                {activeIssues.length > 0 && (
                  <Badge
                    variant="outline"
                    className={
                      activeErrorCount > 0
                        ? "border-destructive/40 bg-destructive/10 text-destructive"
                        : "border-warning/40 bg-warning/10 text-warning"
                    }
                  >
                    <AlertTriangle className="mr-1 size-3" />
                    {activeIssues.length} 处审查待核对
                  </Badge>
                )}
              </div>
              <p className="mt-0.5 text-xs text-muted-foreground">
                {activeDraft.content.replace(/\s+/g, "").length.toLocaleString()} 字 · v
                {activeDraft.version}
              </p>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {activeIssues.length > 0 && (
                <Button
                  variant="outline"
                  size="sm"
                  className="border-destructive/40 text-xs text-destructive hover:bg-destructive/10"
                  onClick={() => onJumpToReview(activeDraft.id)}
                >
                  查看本章审查问题
                </Button>
              )}
              <Button
                variant="outline"
                size="sm"
                className="text-xs"
                disabled={disabled || editing}
                onClick={() => onRegenerateDraft(activeDraft)}
              >
                <RotateCcw className="size-3.5" />
                重新生成本章
              </Button>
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
            </div>
          </div>

          <div className="flex-1 p-5 sm:p-7">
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
