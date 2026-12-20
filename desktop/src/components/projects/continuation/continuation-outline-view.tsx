"use client";

import { useMemo, useState } from "react";
import {
  ArrowDownUp,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  Pencil,
  Plus,
  Search,
  Sparkles,
  Trash2,
} from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { ArcProgressCard } from "@/components/projects/continuation/arc-progress-card";
import type {
  ContinuationPlanView,
  DraftChapterView,
  OutlineItem,
} from "@/lib/continuation-view";
import { cn } from "@/lib/utils";

export function ContinuationOutlineView({
  projectId,
  plan,
  drafts,
  chaptersPerRound = 4,
  disabled,
  onPlanUpdated,
  onGenerateOutline,
  onOpenSettings,
}: {
  projectId: string;
  plan: ContinuationPlanView;
  drafts: DraftChapterView[];
  chaptersPerRound?: number;
  disabled: boolean;
  onPlanUpdated: (plan: ContinuationPlanView) => void;
  onGenerateOutline: (options: { append: boolean; stageNote?: string }) => void;
  onOpenSettings?: () => void;
}) {
  const [editingItems, setEditingItems] = useState<OutlineItem[] | null>(null);
  const [saving, setSaving] = useState(false);
  const [showAppendNote, setShowAppendNote] = useState(false);
  const [stageNote, setStageNote] = useState("");
  const [searchQuery, setSearchQuery] = useState("");
  const [statusFilter, setStatusFilter] = useState<"all" | "pending" | "written">("all");
  const [newestFirst, setNewestFirst] = useState(false);
  const [expandedIndices, setExpandedIndices] = useState<Set<number>>(() => new Set());

  const draftsByIndex = useMemo(() => new Map(drafts.map((d) => [d.index, d])), [drafts]);

  const writtenCount = useMemo(
    () => plan.outline.filter((it) => draftsByIndex.has(it.index)).length,
    [draftsByIndex, plan.outline],
  );
  const pendingCount = plan.outline.length - writtenCount;

  const filteredOutline = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    const list = plan.outline.filter((item) => {
      const hasDraft = draftsByIndex.has(item.index);
      if (statusFilter === "written" && !hasDraft) return false;
      if (statusFilter === "pending" && hasDraft) return false;
      if (!q) return true;
      const draft = draftsByIndex.get(item.index);
      const chapNum = String(draft?.chapterNumber ?? item.chapterNumber ?? item.index);
      return (
        chapNum.includes(q) ||
        `第${chapNum}章`.includes(q) ||
        item.title.toLowerCase().includes(q) ||
        item.summary.toLowerCase().includes(q)
      );
    });
    return newestFirst ? [...list].reverse() : list;
  }, [draftsByIndex, newestFirst, plan.outline, searchQuery, statusFilter]);

  const allExpanded =
    filteredOutline.length > 0 && filteredOutline.every((it) => expandedIndices.has(it.index));

  function toggleExpand(index: number) {
    setExpandedIndices((prev) => {
      const next = new Set(prev);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });
  }

  function toggleExpandAll() {
    if (allExpanded) {
      setExpandedIndices(new Set());
    } else {
      setExpandedIndices(new Set(filteredOutline.map((it) => it.index)));
    }
  }

  function startEdit() {
    setEditingItems(plan.outline.map((item) => ({ ...item, beats: [...item.beats] })));
  }

  function updateItem(idx: number, patch: Partial<OutlineItem>) {
    setEditingItems((prev) =>
      prev ? prev.map((it, i) => (i === idx ? { ...it, ...patch } : it)) : prev,
    );
  }

  function addItem() {
    setEditingItems((prev) =>
      prev
        ? [
            ...prev,
            {
              index: prev.length + 1,
              title: "",
              summary: "",
              beats: [],
              relatedThreads: [],
            },
          ]
        : prev,
    );
  }

  function removeItem(idx: number) {
    setEditingItems((prev) =>
      prev
        ? prev.filter((_, i) => i !== idx).map((it, i) => ({ ...it, index: i + 1 }))
        : prev,
    );
  }

  async function saveOutline() {
    if (!editingItems) return;
    const cleaned = editingItems.map((it, i) => ({
      ...it,
      index: i + 1,
      title: it.title.trim(),
    }));
    if (cleaned.some((it) => !it.title)) {
      notify.error("每一章都要填写标题。");
      return;
    }
    setSaving(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/plans/${plan.id}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ outline: cleaned }),
      });
      const data = (await res.json()) as { plan?: ContinuationPlanView; error?: string };
      if (!res.ok || !data.plan) throw new Error(data.error ?? "保存章纲失败");
      onPlanUpdated(data.plan);
      setEditingItems(null);
      notify.success("章纲已保存");
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "保存章纲失败");
    } finally {
      setSaving(false);
    }
  }

  function triggerAppend() {
    onGenerateOutline({ append: plan.outline.length > 0, stageNote: stageNote.trim() || undefined });
    setStageNote("");
    setShowAppendNote(false);
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="shrink-0">
        <ArcProgressCard
          projectId={projectId}
          planId={plan.id}
          draftCount={drafts.length}
          progress={plan.arcProgress}
          planDone={plan.status === "done"}
          disabled={disabled}
          onPlanUpdated={onPlanUpdated}
          onOpenSettings={onOpenSettings}
        />
      </div>

      <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border bg-card">
        {/* Fixed Header & Filter Bar */}
        <div className="shrink-0 space-y-2.5 border-b px-4 py-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-sm font-semibold">
                章纲规划（{plan.outline.length} 章）
              </h2>
              {plan.arcStatus === "concluding" && (
                <Badge variant="outline" className="border-success/40 text-success">
                  本篇已规划收束
                </Badge>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {!editingItems && (
                <>
                  <Button
                    variant="outline"
                    size="sm"
                    className="h-7 px-2.5 text-xs"
                    disabled={disabled}
                    onClick={() => setShowAppendNote((v) => !v)}
                  >
                    <Sparkles className="size-3.5" />
                    {plan.outline.length > 0 ? "追加下一轮" : "AI 生成章纲"}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    className="h-7 px-2.5 text-xs"
                    disabled={disabled}
                    onClick={startEdit}
                  >
                    <Pencil className="size-3.5" />
                    编辑章纲
                  </Button>
                </>
              )}
            </div>
          </div>

          {!editingItems && plan.outline.length > 0 && (
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-1.5">
                <div className="relative w-48 sm:w-56">
                  <Search className="pointer-events-none absolute left-2 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                  <Input
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                    placeholder="搜章号、标题或概要…"
                    aria-label="搜索章纲"
                    className="h-7 pl-7 pr-2 text-xs"
                  />
                </div>
                <div className="flex rounded-md border bg-muted/40 p-0.5 text-xs">
                  {(
                    [
                      ["all", `全部 ${plan.outline.length}`],
                      ["pending", `待写 ${pendingCount}`],
                      ["written", `已写 ${writtenCount}`],
                    ] as const
                  ).map(([val, label]) => (
                    <button
                      key={val}
                      type="button"
                      onClick={() => setStatusFilter(val)}
                      className={cn(
                        "cursor-pointer rounded px-2 py-0.5 text-[11px] transition-colors",
                        statusFilter === val
                          ? "bg-background font-medium text-foreground shadow-2xs"
                          : "text-muted-foreground hover:text-foreground",
                      )}
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>

              <div className="flex items-center gap-1.5">
                <Button
                  type="button"
                  variant={newestFirst ? "secondary" : "outline"}
                  size="sm"
                  className="h-7 gap-1 px-2 text-[11px]"
                  onClick={() => setNewestFirst((v) => !v)}
                >
                  <ArrowDownUp className="size-3" />
                  {newestFirst ? "最新优先" : "正序"}
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  className="h-7 gap-1 px-2 text-[11px] text-muted-foreground"
                  onClick={toggleExpandAll}
                >
                  <ChevronsDownUp className="size-3" />
                  {allExpanded ? "全部收起" : "全部展开"}
                </Button>
              </div>
            </div>
          )}

          {showAppendNote && !editingItems && (
            <div className="space-y-2 rounded-lg border bg-muted/30 p-3">
              <div className="text-xs font-medium">
                {plan.outline.length > 0
                  ? `追加下一轮章纲（常规 ${chaptersPerRound} 章，末轮可少写）· 可选插话`
                  : `生成首轮章纲（常规 ${chaptersPerRound} 章）· 可选补充要求`}
              </div>
              <Textarea
                rows={2}
                value={stageNote}
                disabled={disabled}
                onChange={(e) => setStageNote(e.target.value)}
                placeholder="留空则按创作方向与篇章进度自动推进；仅当你想临时调整接下来几章的节奏或事件时填写…"
                className="text-xs"
              />
              <div className="flex justify-end gap-2">
                <Button variant="ghost" size="sm" onClick={() => setShowAppendNote(false)}>
                  取消
                </Button>
                <Button size="sm" disabled={disabled} onClick={triggerAppend}>
                  开始生成章纲
                </Button>
              </div>
            </div>
          )}
        </div>

        {/* Scrollable Outline Body */}
        <div className="min-h-0 flex-1 overflow-y-auto p-4">
          {editingItems ? (
            <div className="space-y-2.5">
              {editingItems.map((item, idx) => (
                <div key={idx} className="space-y-2 rounded-lg border bg-background p-3">
                  <div className="flex items-center gap-2">
                    <span className="shrink-0 font-mono text-xs text-muted-foreground">
                      #{idx + 1}
                    </span>
                    <Input
                      value={item.title}
                      onChange={(e) => updateItem(idx, { title: e.target.value })}
                      placeholder="章节标题"
                      className="h-8 text-sm font-medium"
                    />
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="删除该章"
                      onClick={() => removeItem(idx)}
                    >
                      <Trash2 className="size-3.5 text-muted-foreground" />
                    </Button>
                  </div>
                  <Textarea
                    rows={2}
                    value={item.summary}
                    onChange={(e) => updateItem(idx, { summary: e.target.value })}
                    placeholder="本章概要"
                    className="text-xs"
                  />
                  <Input
                    value={item.beats.join("；")}
                    onChange={(e) =>
                      updateItem(idx, {
                        beats: e.target.value
                          .split(/[；;]/)
                          .map((s) => s.trim())
                          .filter(Boolean),
                      })
                    }
                    placeholder="关键节拍（用分号分隔）"
                    className="h-8 text-xs"
                  />
                </div>
              ))}
            </div>
          ) : plan.outline.length === 0 ? (
            <div className="rounded-lg border border-dashed py-10 text-center text-xs text-muted-foreground">
              尚无章纲。你可以点击上方「AI 生成章纲」，或直接点击右上角「开始自动续写」让系统自动排纲并写稿。
            </div>
          ) : filteredOutline.length === 0 ? (
            <div className="rounded-lg border border-dashed py-8 text-center text-xs text-muted-foreground">
              当前筛选条件下没有匹配的章纲
            </div>
          ) : (
            <ol className="space-y-2">
              {filteredOutline.map((item) => {
                const draft = draftsByIndex.get(item.index);
                const words = draft ? draft.content.replace(/\s+/g, "").length : 0;
                const chapNum = draft?.chapterNumber ?? item.chapterNumber ?? item.index;
                const isExpanded = expandedIndices.has(item.index);
                const hasDetails =
                  item.beats.length > 0 || item.relatedThreads.length > 0 || item.summary.length > 50;
                return (
                  <li
                    key={item.index}
                    className={cn(
                      "rounded-lg border transition-colors",
                      draft ? "bg-background" : "border-dashed bg-background/60",
                    )}
                  >
                    <button
                      type="button"
                      aria-expanded={isExpanded}
                      onClick={() => toggleExpand(item.index)}
                      className="flex w-full cursor-pointer items-start justify-between gap-2 px-3 py-2.5 text-left hover:bg-muted/30"
                    >
                      <div className="flex min-w-0 flex-1 items-start gap-2">
                        <span className="mt-0.5 shrink-0 text-muted-foreground">
                          {isExpanded ? (
                            <ChevronDown className="size-3.5" />
                          ) : (
                            <ChevronRight className="size-3.5" />
                          )}
                        </span>
                        <div className="min-w-0 flex-1 space-y-0.5">
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="text-sm font-semibold">
                              第 {chapNum} 章 · {item.title}
                            </span>
                            {!isExpanded && (item.beats.length > 0 || item.relatedThreads.length > 0) && (
                              <span className="text-[11px] text-muted-foreground">
                                {item.beats.length > 0 ? `${item.beats.length} 节拍` : ""}
                                {item.beats.length > 0 && item.relatedThreads.length > 0 ? " · " : ""}
                                {item.relatedThreads.length > 0 ? `${item.relatedThreads.length} 线索` : ""}
                              </span>
                            )}
                          </div>
                          {item.summary && (
                            <p
                              className={cn(
                                "text-xs leading-relaxed text-muted-foreground",
                                !isExpanded && "line-clamp-1",
                              )}
                            >
                              {item.summary}
                            </p>
                          )}
                        </div>
                      </div>
                      <div className="shrink-0">
                        {draft ? (
                          <Badge variant="outline" className="border-success/40 text-[11px] text-success">
                            已写 · {words.toLocaleString()} 字
                          </Badge>
                        ) : (
                          <Badge variant="secondary" className="text-[11px]">
                            待写正文
                          </Badge>
                        )}
                      </div>
                    </button>

                    {isExpanded && hasDetails && (item.beats.length > 0 || item.relatedThreads.length > 0) && (
                      <div className="border-t bg-muted/15 px-3 py-2.5 pl-8">
                        <div className="flex flex-wrap gap-1.5 text-xs">
                          {item.beats.length > 0 && (
                            <span className="rounded border bg-background px-2 py-0.5 text-muted-foreground">
                              节拍：{item.beats.join(" → ")}
                            </span>
                          )}
                          {item.relatedThreads.map((t, i) => (
                            <span key={i} className="rounded bg-secondary px-2 py-0.5 text-muted-foreground">
                              线索：{t}
                            </span>
                          ))}
                        </div>
                      </div>
                    )}
                  </li>
                );
              })}
            </ol>
          )}
        </div>

        {/* Pinned Edit Mode Footer */}
        {editingItems && (
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-t bg-muted/15 px-4 py-2.5">
            <Button variant="outline" size="sm" onClick={addItem}>
              <Plus className="size-3.5" />
              添加一章
            </Button>
            <div className="flex gap-2">
              <Button variant="outline" size="sm" disabled={saving} onClick={() => setEditingItems(null)}>
                取消
              </Button>
              <Button size="sm" disabled={saving} onClick={() => void saveOutline()}>
                {saving ? "保存中…" : "保存章纲"}
              </Button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
