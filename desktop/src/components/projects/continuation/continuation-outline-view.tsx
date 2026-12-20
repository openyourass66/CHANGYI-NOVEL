"use client";

import { useState } from "react";
import { Pencil, Plus, Sparkles, Trash2 } from "lucide-react";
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

  const draftsByIndex = new Map(drafts.map((d) => [d.index, d]));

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
    <div className="space-y-4">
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

      <div className="space-y-4 rounded-xl border bg-card p-4 sm:p-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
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
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {!editingItems && (
            <>
              <Button
                variant="outline"
                size="sm"
                className="text-xs"
                disabled={disabled}
                onClick={() => setShowAppendNote((v) => !v)}
              >
                <Sparkles className="size-3.5" />
                {plan.outline.length > 0 ? "追加下一轮" : "AI 生成章纲"}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                className="text-xs"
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

      {showAppendNote && !editingItems && (
        <div className="space-y-2.5 rounded-lg border bg-muted/30 p-3.5">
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

      {editingItems ? (
        <div className="space-y-3">
          {editingItems.map((item, idx) => (
            <div key={idx} className="space-y-2 rounded-lg border bg-background p-3.5">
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
          <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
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
        </div>
      ) : plan.outline.length === 0 ? (
        <div className="rounded-lg border border-dashed py-10 text-center text-xs text-muted-foreground">
          尚无章纲。你可以点击上方「AI 生成章纲」，或直接点击右上角「开始自动续写」让系统自动排纲并写稿。
        </div>
      ) : (
        <ol className="space-y-2.5">
          {plan.outline.map((item) => {
            const draft = draftsByIndex.get(item.index);
            const words = draft ? draft.content.replace(/\s+/g, "").length : 0;
            const chapNum = draft?.chapterNumber ?? item.chapterNumber ?? item.index;
            return (
              <li
                key={item.index}
                className={
                  draft
                    ? "rounded-lg border bg-background p-3.5"
                    : "rounded-lg border border-dashed bg-background/60 p-3.5"
                }
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-sm font-semibold">
                    第 {chapNum} 章 · {item.title}
                  </span>
                  {draft ? (
                    <Badge variant="outline" className="border-success/40 text-success">
                      已写正文 · {words.toLocaleString()} 字
                    </Badge>
                  ) : (
                    <Badge variant="secondary">待写正文</Badge>
                  )}
                </div>
                {item.summary && (
                  <p className="mt-1.5 text-xs leading-relaxed text-muted-foreground">
                    {item.summary}
                  </p>
                )}
                {(item.beats.length > 0 || item.relatedThreads.length > 0) && (
                  <div className="mt-2 flex flex-wrap gap-1.5 text-xs">
                    {item.beats.length > 0 && (
                      <span className="rounded border px-2 py-0.5 text-muted-foreground">
                        节拍：{item.beats.join(" → ")}
                      </span>
                    )}
                    {item.relatedThreads.map((t, i) => (
                      <span key={i} className="rounded bg-secondary px-2 py-0.5 text-muted-foreground">
                        线索：{t}
                      </span>
                    ))}
                  </div>
                )}
              </li>
            );
          })}
        </ol>
      )}
      </div>
    </div>
  );
}
