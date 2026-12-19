"use client";

import { useEffect, useState } from "react";
import { X } from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import type {
  AutoFixMode,
  ContinuationPlanView,
  CreationSettingsView,
} from "@/lib/continuation-view";

export type GuardrailSettings = {
  autoFixMode: AutoFixMode;
  batchReview: boolean;
  batchMemory: boolean;
  coreMemoryFirst: boolean;
  maxChaptersPerRun: number;
  targetDraftChars: number;
};

export function extractGuardrails(creation: CreationSettingsView | null): GuardrailSettings {
  return {
    autoFixMode: creation?.autoFixMode ?? "error_only",
    batchReview: creation?.batchReview ?? true,
    batchMemory: creation?.batchMemory ?? true,
    coreMemoryFirst: creation?.coreMemoryFirst ?? true,
    maxChaptersPerRun: creation?.maxChaptersPerRun ?? 30,
    targetDraftChars: creation?.targetDraftChars ?? 2000,
  };
}

export function CreationSettingsDrawer({
  open,
  onClose,
  projectId,
  plan,
  creation,
  disabled,
  onSaved,
}: {
  open: boolean;
  onClose: () => void;
  projectId: string;
  plan: ContinuationPlanView | null;
  creation: CreationSettingsView | null;
  disabled: boolean;
  onSaved: (nextCreation: CreationSettingsView, nextPlan?: ContinuationPlanView) => void;
}) {
  const [redline, setRedline] = useState("");
  const [blueprint, setBlueprint] = useState("");
  const [autoFixMode, setAutoFixMode] = useState<AutoFixMode>("error_only");
  const [batchReview, setBatchReview] = useState(true);
  const [batchMemory, setBatchMemory] = useState(true);
  const [coreMemoryFirst, setCoreMemoryFirst] = useState(true);
  const [maxChaptersPerRun, setMaxChaptersPerRun] = useState(30);
  const [targetDraftChars, setTargetDraftChars] = useState(2000);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    setRedline(plan?.creationRequirement ?? creation?.requirement ?? "");
    setBlueprint(plan?.summary ?? "");
    const g = extractGuardrails(creation);
    setAutoFixMode(g.autoFixMode);
    setBatchReview(g.batchReview);
    setBatchMemory(g.batchMemory);
    setCoreMemoryFirst(g.coreMemoryFirst);
    setMaxChaptersPerRun(g.maxChaptersPerRun);
    setTargetDraftChars(g.targetDraftChars);
  }, [open, plan, creation]);

  if (!open) return null;

  async function handleSave() {
    const cap = Math.max(1, Math.min(100, Math.round(maxChaptersPerRun || 30)));
    const targetChars = Math.max(1000, Math.min(6000, Math.round(targetDraftChars || 2000)));
    setSaving(true);
    try {
      const creationRes = await fetch(`/api/projects/${projectId}/creation`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          requirement: redline,
          startChapterId: null,
          branchMode: "free",
          autoFixMode,
          batchReview,
          batchMemory,
          coreMemoryFirst,
          maxChaptersPerRun: cap,
          targetDraftChars: targetChars,
        }),
      });
      const creationData = (await creationRes.json()) as {
        creation?: CreationSettingsView;
        error?: string;
      };
      if (!creationRes.ok || !creationData.creation) {
        throw new Error(creationData.error ?? "保存创作设置失败");
      }

      let updatedPlan: ContinuationPlanView | undefined;
      if (plan) {
        const planRes = await fetch(`/api/projects/${projectId}/plans/${plan.id}`, {
          method: "PATCH",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            summary: blueprint,
            creationRequirement: redline,
          }),
        });
        const planData = (await planRes.json()) as {
          plan?: ContinuationPlanView;
          error?: string;
        };
        if (planRes.ok && planData.plan) {
          updatedPlan = planData.plan;
        }
      }

      onSaved(creationData.creation, updatedPlan);
      notify.success("已保存创作红线、长篇蓝图与分轮护栏设置");
      onClose();
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "保存创作设置失败");
    } finally {
      setSaving(false);
    }
  }

  return (
    <div
      className="fixed inset-x-0 bottom-0 top-14 z-40 flex justify-end bg-black/40 backdrop-blur-[1px]"
      role="dialog"
      aria-modal="true"
      aria-label="创作设置"
    >
      <div className="flex h-full w-full max-w-lg flex-col border-l bg-card shadow-xl">
        <div className="flex items-center justify-between border-b px-5 py-4">
          <div className="min-w-0">
            <h2 className="truncate text-base font-semibold">
              创作设置{plan ? ` · ${plan.direction}` : ""}
            </h2>
            <p className="text-xs text-muted-foreground">
              平时收起不占首屏，定好一次即可无人值守滚动推进几十章。
            </p>
          </div>
          <Button variant="ghost" size="icon-sm" aria-label="关闭创作设置" onClick={onClose}>
            <X className="size-4" />
          </Button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto px-5 py-4">
          {/* Layer 1: Redlines */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="drawer-redline" className="text-sm font-medium">
                1. 创作红线（短约束 · 每章必带）
              </Label>
              <span className="text-xs text-muted-foreground">建议 300 字内</span>
            </div>
            <Textarea
              id="drawer-redline"
              rows={4}
              value={redline}
              disabled={saving || disabled}
              onChange={(e) => setRedline(e.target.value)}
              placeholder="例如：第一人称视角；保持原著民俗悬疑与克制情感基调；施法须讲规矩与代价，不得凭空开挂。"
              className="text-xs leading-relaxed"
            />
            <p className="text-xs text-muted-foreground">
              红线会随每章写作和审查注入，保证写满上百章人设与基调不跑偏。
            </p>
          </div>

          {/* Layer 2: Long-Arc Blueprint */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="drawer-blueprint" className="text-sm font-medium">
                2. 长篇方向蓝图（仅排章纲时全量参考）
              </Label>
              <span className="text-xs text-success">不塞进单章正文，防剧透省 Token</span>
            </div>
            <Textarea
              id="drawer-blueprint"
              rows={6}
              value={blueprint}
              disabled={saving || disabled || !plan}
              onChange={(e) => setBlueprint(e.target.value)}
              placeholder={
                plan
                  ? "填写本方向的整体分卷走向、主要矛盾与预期收束方式（可容纳数千字）…"
                  : "先创建或选择一个续写方向后，即可编辑该方向的长篇蓝图。"
              }
              className="text-xs leading-relaxed"
            />
          </div>

          {/* Layer 3: Guardrails */}
          <div className="space-y-3 border-t pt-4">
            <div className="text-sm font-medium">3. 自动化与省 Token 护栏</div>

            <label className="flex cursor-pointer items-start gap-2.5 text-xs">
              <input
                type="checkbox"
                checked={batchReview}
                disabled={saving || disabled}
                onChange={(e) => setBatchReview(e.target.checked)}
                className="mt-0.5 size-3.5 accent-primary"
              />
              <span>
                <strong>每轮自动批量硬伤审查</strong>（每 4–6 章合并 1–2 次请求，比逐章审查省约 60% Token）
              </span>
            </label>

            <label className="flex cursor-pointer items-start gap-2.5 text-xs">
              <input
                type="checkbox"
                checked={batchMemory}
                disabled={saving || disabled}
                onChange={(e) => setBatchMemory(e.target.checked)}
                className="mt-0.5 size-3.5 accent-primary"
              />
              <span>
                <strong>每轮结束 1 次批量沉淀记忆与卷摘要</strong>（生成 ~250 字卷摘要与核心增量，长篇不遗忘）
              </span>
            </label>

            <label className="flex cursor-pointer items-start gap-2.5 text-xs">
              <input
                type="checkbox"
                checked={coreMemoryFirst}
                disabled={saving || disabled}
                onChange={(e) => setCoreMemoryFirst(e.target.checked)}
                className="mt-0.5 size-3.5 accent-primary"
              />
              <span>
                <strong>核心记忆优先模式</strong>（已有核心记忆时使用恒定精简窗口，不强塞 3 章完整原著）
              </span>
            </label>

            <div className="grid gap-3 pt-1 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor="drawer-autofix" className="text-xs">
                  防脏记忆修订策略
                </Label>
                <Select
                  value={autoFixMode}
                  disabled={saving || disabled}
                  onValueChange={(v) => setAutoFixMode(v as AutoFixMode)}
                >
                  <SelectTrigger id="drawer-autofix" className="h-8 text-xs">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="error_only">仅自动修严重硬伤（推荐）</SelectItem>
                    <SelectItem value="none">只标问题，不自动重写</SelectItem>
                    <SelectItem value="all">自动修订严重与警告</SelectItem>
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="drawer-maxcap" className="text-xs">
                  单次安全上限（章）
                </Label>
                <Input
                  id="drawer-maxcap"
                  type="number"
                  min={1}
                  max={100}
                  value={maxChaptersPerRun}
                  disabled={saving || disabled}
                  onChange={(e) => setMaxChaptersPerRun(Number(e.target.value))}
                  className="h-8 text-xs font-mono"
                />
              </div>

              <div className="space-y-1.5 sm:col-span-2">
                <Label htmlFor="drawer-target-chars" className="text-xs">
                  单章目标字数（默认 2000 字；低于 800 字才视为异常截断重试）
                </Label>
                <Input
                  id="drawer-target-chars"
                  type="number"
                  min={1000}
                  max={6000}
                  step={100}
                  value={targetDraftChars}
                  disabled={saving || disabled}
                  onChange={(e) => setTargetDraftChars(Number(e.target.value))}
                  className="h-8 max-w-44 text-xs font-mono"
                />
              </div>
            </div>
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t px-5 py-3">
          <Button variant="outline" size="sm" disabled={saving} onClick={onClose}>
            取消
          </Button>
          <Button size="sm" disabled={saving || disabled} onClick={() => void handleSave()}>
            {saving ? "保存中…" : "保存设置"}
          </Button>
        </div>
      </div>
    </div>
  );
}
