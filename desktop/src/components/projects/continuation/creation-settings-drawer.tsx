"use client";

import { useState } from "react";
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
import type { ProfileView } from "@/lib/ai/profiles";
import type {
  AutoFixMode,
  ContinuationPlanView,
  CreationSettingsView,
  LengthMode,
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
  onClose,
  projectId,
  plan,
  creation,
  profiles,
  profileId: initialProfileId,
  onProfileChange,
  lengthMode: initialLengthMode,
  onLengthModeChange,
  targetChapters: initialTargetChapters,
  onTargetChaptersChange,
  disabled,
  onSaved,
}: {
  onClose: () => void;
  projectId: string;
  plan: ContinuationPlanView | null;
  creation: CreationSettingsView | null;
  profiles: ProfileView[];
  profileId: string;
  onProfileChange: (id: string) => void;
  lengthMode: LengthMode;
  onLengthModeChange: (mode: LengthMode) => void;
  targetChapters: number;
  onTargetChaptersChange: (n: number) => void;
  disabled: boolean;
  onSaved: (nextCreation: CreationSettingsView, nextPlan?: ContinuationPlanView) => void;
}) {
  const defaults = extractGuardrails(creation);
  const [profileId, setProfileId] = useState(initialProfileId);
  const [lengthMode, setLengthMode] = useState(initialLengthMode);
  const [targetChapters, setTargetChapters] = useState(String(initialTargetChapters));
  const [planVersion] = useState(plan?.version);
  const [redline, setRedline] = useState(plan?.creationRequirement ?? creation?.requirement ?? "");
  const [blueprint, setBlueprint] = useState(plan?.summary ?? "");
  const [autoFixMode, setAutoFixMode] = useState(defaults.autoFixMode);
  const [batchReview, setBatchReview] = useState(defaults.batchReview);
  const [batchMemory, setBatchMemory] = useState(defaults.batchMemory);
  const [coreMemoryFirst, setCoreMemoryFirst] = useState(defaults.coreMemoryFirst);
  const [maxChaptersPerRun, setMaxChaptersPerRun] = useState(defaults.maxChaptersPerRun);
  const [targetDraftChars, setTargetDraftChars] = useState(defaults.targetDraftChars);
  const [saving, setSaving] = useState(false);

  async function handleSave() {
    const count = Number(targetChapters);
    if (lengthMode === "fixed" && (!Number.isInteger(count) || count < 1 || count > 100)) {
      notify.error("指定续写章数应为 1 到 100 之间的整数。");
      return;
    }
    const cap = Math.max(1, Math.min(100, Math.round(maxChaptersPerRun || 30)));
    const targetChars = Math.max(1000, Math.min(6000, Math.round(targetDraftChars || 2000)));
    setSaving(true);
    try {
      const creationRes = await fetch(`/api/projects/${projectId}/creation`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          requirement: redline,
          plan: plan ? { id: plan.id, version: planVersion, summary: blueprint.trim() || null } : undefined,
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
        plan?: ContinuationPlanView;
        error?: string;
      };
      if (!creationRes.ok || !creationData.creation || (plan && !creationData.plan)) {
        throw new Error(creationData.error ?? "保存创作设置失败");
      }

      onProfileChange(profileId);
      onLengthModeChange(lengthMode);
      if (lengthMode === "fixed") onTargetChaptersChange(count);
      onSaved(creationData.creation, creationData.plan);
      notify.success("创作设置已保存");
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
        <div className="flex items-center justify-between border-b px-5 py-3.5">
          <h2 className="truncate text-base font-semibold">
            创作设置{plan ? ` · ${plan.direction}` : ""}
          </h2>
          <Button variant="ghost" size="icon-sm" aria-label="关闭创作设置" disabled={saving} onClick={onClose}>
            <X className="size-4" />
          </Button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto px-5 py-4">
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor="drawer-profile" className="text-xs font-medium">
                模型档案
              </Label>
              <Select
                value={profileId}
                onValueChange={setProfileId}
                disabled={saving || disabled || profiles.length === 0}
              >
                <SelectTrigger id="drawer-profile" aria-label="选择模型档案" className="h-8 text-xs">
                  <SelectValue placeholder="请先在设置中配置模型" />
                </SelectTrigger>
                <SelectContent>
                  {profiles.map((p) => (
                    <SelectItem key={p.id} value={p.id}>
                      {p.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="drawer-length-mode" className="text-xs font-medium">
                续写篇幅模式
              </Label>
              <Select
                value={lengthMode}
                onValueChange={(v) => setLengthMode(v as LengthMode)}
                disabled={saving || disabled}
              >
                <SelectTrigger id="drawer-length-mode" aria-label="选择篇幅模式" className="h-8 text-xs">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="auto_arc">按蓝图自然完结</SelectItem>
                  <SelectItem value="fixed">指定章数…</SelectItem>
                </SelectContent>
              </Select>
            </div>

            {lengthMode === "fixed" && (
              <div className="space-y-1.5 sm:col-span-2">
                <Label htmlFor="drawer-target-chapters" className="text-xs">
                  本次指定续写章数（1–100）
                </Label>
                <Input
                  id="drawer-target-chapters"
                  aria-label="指定续写章数"
                  type="number"
                  min={1}
                  max={100}
                  value={targetChapters}
                  disabled={saving || disabled}
                  onChange={(e) => setTargetChapters(e.target.value)}
                  className="h-8 w-28 font-mono text-xs"
                />
              </div>
            )}
          </div>

          {/* Layer 1: Redlines */}
          <div className="space-y-1.5 border-t pt-4">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="drawer-redline" className="text-sm font-medium">
                创作红线（每章必带）
              </Label>
              <span className="text-xs text-muted-foreground">建议 300 字内</span>
            </div>
            <Textarea
              id="drawer-redline"
              rows={4}
              value={redline}
              disabled={saving || disabled}
              onChange={(e) => setRedline(e.target.value)}
              placeholder="人称视角、文风基调、不可打破的角色/规则红线…"
              className="text-xs leading-relaxed"
            />
          </div>

          {/* Layer 2: Long-Arc Blueprint */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="drawer-blueprint" className="text-sm font-medium">
                长篇方向蓝图（仅排章纲参考）
              </Label>
              <span className="text-xs text-muted-foreground">不塞进单章正文</span>
            </div>
            <Textarea
              id="drawer-blueprint"
              rows={5}
              value={blueprint}
              disabled={saving || disabled || !plan}
              onChange={(e) => setBlueprint(e.target.value)}
              placeholder={
                plan
                  ? "填写整体分卷走向、主要矛盾与预期收束…"
                  : "先创建或选择一个方向后可编辑蓝图。"
              }
              className="text-xs leading-relaxed"
            />
          </div>

          {/* Layer 3: Advanced Guardrails (Collapsed by default to reduce clutter) */}
          <details className="rounded-lg border bg-muted/20 p-3">
            <summary className="cursor-pointer text-xs font-medium text-muted-foreground">
              高级护栏与字数设置（默认已优化，一般无需修改）
            </summary>
            <div className="mt-3 space-y-2.5">
              <label className="flex cursor-pointer items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  checked={batchReview}
                  disabled={saving || disabled}
                  onChange={(e) => setBatchReview(e.target.checked)}
                  className="size-3.5 accent-primary"
                />
                <span>每轮批量硬伤审查</span>
              </label>
              <label className="flex cursor-pointer items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  checked={batchMemory}
                  disabled={saving || disabled}
                  onChange={(e) => setBatchMemory(e.target.checked)}
                  className="size-3.5 accent-primary"
                />
                <span>每轮 1 次批量沉淀卷摘要与记忆</span>
              </label>
              <label className="flex cursor-pointer items-center gap-2 text-xs">
                <input
                  type="checkbox"
                  checked={coreMemoryFirst}
                  disabled={saving || disabled}
                  onChange={(e) => setCoreMemoryFirst(e.target.checked)}
                  className="size-3.5 accent-primary"
                />
                <span>核心记忆优先（恒定精简窗口）</span>
              </label>

              <div className="grid gap-3 pt-1 sm:grid-cols-2">
                <div className="space-y-1">
                  <Label htmlFor="drawer-autofix" className="text-xs">
                    自动修订策略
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
                      <SelectItem value="error_only">仅自动修严重矛盾（推荐）</SelectItem>
                      <SelectItem value="none">只标不自动修</SelectItem>
                      <SelectItem value="all">修订严重与警告</SelectItem>
                    </SelectContent>
                  </Select>
                </div>

                <div className="space-y-1">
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
                    className="h-8 font-mono text-xs"
                  />
                </div>

                <div className="space-y-1 sm:col-span-2">
                  <Label htmlFor="drawer-target-chars" className="text-xs">
                    单章目标字数（默认 2000，低于 800 字才重试）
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
                    className="h-8 max-w-40 font-mono text-xs"
                  />
                </div>
              </div>
            </div>
          </details>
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
