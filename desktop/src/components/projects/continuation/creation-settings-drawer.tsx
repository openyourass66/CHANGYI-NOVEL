"use client";

import { useMemo, useState } from "react";
import {
  ArrowRightLeft,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  FileText,
  Lock,
  Plus,
  Search,
  ShieldAlert,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { notify } from "@/components/operation-prompt";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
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
import {
  DIRECTION_KIND_META,
  REQUIREMENT_KIND_META,
  type AutoFixMode,
  type ContinuationPlanView,
  type CreationSettingsView,
  type DirectionItem,
  type DirectionItemKind,
  type LengthMode,
  type MigrationPreviewResponse,
  type RequirementItem,
  type RequirementItemKind,
} from "@/lib/continuation-view";
import { cn } from "@/lib/utils";

export type GuardrailSettings = {
  autoFixMode: AutoFixMode;
  batchReview: boolean;
  batchMemory: boolean;
  coreMemoryFirst: boolean;
  maxChaptersPerRun: number;
  targetDraftChars: number;
  chaptersPerRound: number;
};

export function extractGuardrails(creation: CreationSettingsView | null): GuardrailSettings {
  return {
    autoFixMode: creation?.autoFixMode ?? "error_only",
    batchReview: creation?.batchReview ?? true,
    batchMemory: creation?.batchMemory ?? true,
    coreMemoryFirst: creation?.coreMemoryFirst ?? true,
    maxChaptersPerRun: creation?.maxChaptersPerRun ?? 30,
    targetDraftChars: creation?.targetDraftChars ?? 2000,
    chaptersPerRound: creation?.chaptersPerRound ?? 4,
  };
}

function makeItemId(prefix: string): string {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
}

const REQUIREMENT_TEMPLATE_ORDER: RequirementItemKind[] = [
  "source_reference",
  "must_preserve",
  "redline",
  "style_preference",
  "custom",
];

const DIRECTION_TEMPLATE_ORDER: DirectionItemKind[] = [
  "theme",
  "starting_point",
  "rough_arc",
  "must_write",
  "closing_goal",
  "custom",
];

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
  const [chaptersPerRound, setChaptersPerRound] = useState(defaults.chaptersPerRound);
  const [planVersion] = useState(plan?.version);

  const initialReqItems = (
    plan?.requirementItems && plan.requirementItems.length > 0
      ? plan.requirementItems
      : creation?.requirementItems ?? []
  ).map((item) => ({ ...item }));
  const initialDirItems = (plan?.directionItems ?? []).map((item) => ({ ...item }));

  const [requirementItems, setRequirementItems] = useState<RequirementItem[]>(initialReqItems);
  const [directionItems, setDirectionItems] = useState<DirectionItem[]>(initialDirItems);

  const [redline, setRedline] = useState(plan?.creationRequirement ?? creation?.requirement ?? "");
  const [blueprint, setBlueprint] = useState(plan?.summary ?? "");
  const [legacyMigrated, setLegacyMigrated] = useState(
    Boolean(plan?.legacyMigrated || creation?.legacyRequirementMigrated),
  );

  // Migration preview state
  const [migrationPreview, setMigrationPreview] = useState<MigrationPreviewResponse | null>(null);
  const [selectedCandidateIds, setSelectedCandidateIds] = useState<Set<string>>(new Set());
  const [loadingPreview, setLoadingPreview] = useState(false);

  // Advanced guardrails
  const [autoFixMode, setAutoFixMode] = useState(defaults.autoFixMode);
  const [batchReview, setBatchReview] = useState(defaults.batchReview);
  const [batchMemory, setBatchMemory] = useState(defaults.batchMemory);
  const [coreMemoryFirst, setCoreMemoryFirst] = useState(defaults.coreMemoryFirst);
  const [maxChaptersPerRun, setMaxChaptersPerRun] = useState(defaults.maxChaptersPerRun);
  const [targetDraftChars, setTargetDraftChars] = useState(defaults.targetDraftChars);
  const [saving, setSaving] = useState(false);

  // Drawer tab & compact collapsible state
  const [activeTab, setActiveTab] = useState<"basic" | "requirements" | "direction" | "advanced">("basic");
  const [reqSearch, setReqSearch] = useState("");
  const [dirSearch, setDirSearch] = useState("");
  const [expandedReqIds, setExpandedReqIds] = useState<Set<string>>(() => new Set());
  const [expandedDirIds, setExpandedDirIds] = useState<Set<string>>(() => new Set());

  const hasLegacyText = Boolean(redline.trim() || blueprint.trim());
  const showMigrationPrompt = Boolean(plan && hasLegacyText && !legacyMigrated);

  const filteredReqs = useMemo(() => {
    const q = reqSearch.trim().toLowerCase();
    if (!q) return requirementItems;
    return requirementItems.filter((item) => {
      const meta = REQUIREMENT_KIND_META[item.kind];
      return (
        meta.label.toLowerCase().includes(q) ||
        (item.label ?? "").toLowerCase().includes(q) ||
        item.content.toLowerCase().includes(q)
      );
    });
  }, [reqSearch, requirementItems]);

  const filteredDirs = useMemo(() => {
    const q = dirSearch.trim().toLowerCase();
    if (!q) return directionItems;
    return directionItems.filter((item) => {
      const meta = DIRECTION_KIND_META[item.kind];
      return (
        meta.label.toLowerCase().includes(q) ||
        (item.label ?? "").toLowerCase().includes(q) ||
        item.content.toLowerCase().includes(q)
      );
    });
  }, [dirSearch, directionItems]);

  function toggleReqExpand(id: string) {
    setExpandedReqIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function toggleDirExpand(id: string) {
    setExpandedDirIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function addRequirementItem(kind: RequirementItemKind) {
    const meta = REQUIREMENT_KIND_META[kind];
    const id = makeItemId("req");
    setRequirementItems((prev) => [
      ...prev,
      {
        id,
        kind,
        label: kind === "custom" ? "" : undefined,
        content: "",
        strength: meta.defaultStrength,
      },
    ]);
    setExpandedReqIds((prev) => new Set(prev).add(id));
  }

  function updateRequirementItem(id: string, patch: Partial<RequirementItem>) {
    setRequirementItems((prev) =>
      prev.map((item) => (item.id === id ? { ...item, ...patch } : item)),
    );
  }

  function removeRequirementItem(id: string) {
    setRequirementItems((prev) => prev.filter((item) => item.id !== id));
    setExpandedReqIds((prev) => {
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  }

  function addDirectionItem(kind: DirectionItemKind) {
    const meta = DIRECTION_KIND_META[kind];
    const id = makeItemId("dir");
    setDirectionItems((prev) => [
      ...prev,
      {
        id,
        kind,
        label: kind === "custom" ? "" : undefined,
        content: "",
        strength: meta.defaultStrength,
      },
    ]);
    setExpandedDirIds((prev) => new Set(prev).add(id));
  }

  function updateDirectionItem(id: string, patch: Partial<DirectionItem>) {
    setDirectionItems((prev) =>
      prev.map((item) => (item.id === id ? { ...item, ...patch } : item)),
    );
  }

  function removeDirectionItem(id: string) {
    setDirectionItems((prev) => prev.filter((item) => item.id !== id));
    setExpandedDirIds((prev) => {
      const next = new Set(prev);
      next.delete(id);
      return next;
    });
  }

  async function handleLoadMigrationPreview() {
    if (!plan) return;
    setLoadingPreview(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/plans/${plan.id}/migration-preview`, {
        method: "POST",
      });
      const data = (await res.json()) as MigrationPreviewResponse & { error?: string };
      if (!res.ok) throw new Error(data.error ?? "生成拆分预览失败");
      setMigrationPreview(data);
      const allIds = new Set<string>([
        ...(data.requirementCandidates ?? []).map((c) => c.id),
        ...(data.directionCandidates ?? []).map((c) => c.id),
      ]);
      setSelectedCandidateIds(allIds);
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "生成拆分预览失败");
    } finally {
      setLoadingPreview(false);
    }
  }

  function toggleCandidate(id: string) {
    setSelectedCandidateIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  function handleConfirmMigration() {
    if (!migrationPreview) return;
    const chosenReqs = (migrationPreview.requirementCandidates ?? [])
      .filter((c) => selectedCandidateIds.has(c.id))
      .map((c) => ({ ...c, id: makeItemId("req") }));
    const chosenDirs = (migrationPreview.directionCandidates ?? [])
      .filter((c) => selectedCandidateIds.has(c.id))
      .map((c) => ({ ...c, id: makeItemId("dir") }));

    if (chosenReqs.length === 0 && chosenDirs.length === 0) {
      notify.info("未勾选任何条目，已保留旧原文为补充说明。");
      setMigrationPreview(null);
      return;
    }

    setRequirementItems((prev) => [...prev, ...chosenReqs]);
    setDirectionItems((prev) => [...prev, ...chosenDirs]);
    setLegacyMigrated(true);
    setMigrationPreview(null);
    notify.success(
      `已迁入 ${chosenReqs.length} 条创作要求与 ${chosenDirs.length} 条创作方向，点击「保存设置」生效（原文仍保留可查阅）`,
    );
  }

  async function handleSave() {
    const count = Number(targetChapters);
    if (lengthMode === "fixed" && (!Number.isInteger(count) || count < 1 || count > 100)) {
      notify.error("指定续写章数应为 1 到 100 之间的整数。");
      return;
    }
    const perRound = Math.max(1, Math.min(10, Math.round(chaptersPerRound || 4)));
    const cap = Math.max(1, Math.min(100, Math.round(maxChaptersPerRun || 30)));
    const targetChars = Math.max(1000, Math.min(6000, Math.round(targetDraftChars || 2000)));

    const cleanedReqs = requirementItems
      .map((item) => ({
        ...item,
        label: item.label?.trim() || undefined,
        content: item.content.trim(),
      }))
      .filter((item) => item.content.length > 0);

    const cleanedDirs = directionItems
      .map((item) => ({
        ...item,
        label: item.label?.trim() || undefined,
        content: item.content.trim(),
      }))
      .filter((item) => item.content.length > 0);

    setSaving(true);
    try {
      const creationRes = await fetch(`/api/projects/${projectId}/creation`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          requirement: redline,
          requirementItems: cleanedReqs,
          legacyRequirementMigrated: legacyMigrated,
          chaptersPerRound: perRound,
          plan: plan
            ? {
                id: plan.id,
                version: planVersion,
                summary: blueprint.trim() || null,
                requirementItems: cleanedReqs,
                directionItems: cleanedDirs,
                legacyMigrated,
              }
            : undefined,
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
      <div className="flex h-full w-full max-w-2xl flex-col border-l bg-card shadow-xl">
        {/* Header */}
        <div className="flex shrink-0 items-center justify-between border-b px-5 py-3.5">
          <div className="min-w-0">
            <h2 className="truncate text-base font-semibold">
              创作设置{plan ? ` · ${plan.direction}` : ""}
            </h2>
            <p className="text-xs text-muted-foreground">
              配置想写什么、要遵守什么与每轮章数；具体剧情与篇章节奏由 AI 推演并维护进度。
            </p>
          </div>
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="关闭创作设置"
            disabled={saving}
            onClick={onClose}
          >
            <X className="size-4" />
          </Button>
        </div>

        {/* Drawer Sub-Tabs */}
        <div
          role="tablist"
          aria-label="创作设置分类"
          className="flex shrink-0 items-center gap-5 border-b bg-muted/15 px-5 text-xs"
        >
          {(
            [
              { id: "basic", label: "基础参数", badge: showMigrationPrompt ? "迁移" : null },
              { id: "requirements", label: "创作要求", count: requirementItems.length },
              { id: "direction", label: "创作方向", count: directionItems.length },
              { id: "advanced", label: "高级与原文" },
            ] as const
          ).map((tab) => {
            const isActive = activeTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={isActive}
                onClick={() => setActiveTab(tab.id)}
                className={cn(
                  "flex cursor-pointer items-center gap-1.5 border-b-2 py-2.5 transition-colors",
                  isActive
                    ? "border-primary font-semibold text-foreground"
                    : "border-transparent text-muted-foreground hover:text-foreground",
                )}
              >
                <span>{tab.label}</span>
                {"count" in tab && (
                  <span className="rounded bg-muted px-1.5 py-0.5 font-mono text-[10px] leading-none text-muted-foreground">
                    {tab.count}
                  </span>
                )}
                {"badge" in tab && tab.badge && (
                  <span className="size-1.5 rounded-full bg-amber-500" title="有旧版配置可拆分迁移" />
                )}
              </button>
            );
          })}
        </div>

        {/* Scrollable Tab Body */}
        <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-5 py-4">
          {activeTab === "basic" && (
            <>
              {/* Core Run Parameters */}
              <div className="grid gap-3.5 rounded-xl border bg-muted/20 p-3.5 sm:grid-cols-3">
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
                  <Label htmlFor="drawer-chapters-per-round" className="text-xs font-medium">
                    每轮章数（1–10）
                  </Label>
                  <div className="flex items-center gap-1.5">
                    <Input
                      id="drawer-chapters-per-round"
                      aria-label="每轮章数"
                      type="number"
                      min={1}
                      max={10}
                      value={chaptersPerRound}
                      disabled={saving || disabled}
                      onChange={(e) => setChaptersPerRound(Number(e.target.value))}
                      className="h-8 w-16 font-mono text-xs"
                    />
                    <div className="flex items-center gap-1">
                      {[3, 4, 5, 6].map((n) => (
                        <button
                          key={n}
                          type="button"
                          disabled={saving || disabled}
                          onClick={() => setChaptersPerRound(n)}
                          className={cn(
                            "h-7 min-w-7 cursor-pointer rounded-md border px-1.5 font-mono text-[11px] transition-colors",
                            chaptersPerRound === n
                              ? "border-primary bg-primary text-primary-foreground"
                              : "bg-background text-muted-foreground hover:text-foreground",
                          )}
                        >
                          {n}
                        </button>
                      ))}
                    </div>
                  </div>
                </div>

                <div className="space-y-1.5">
                  <Label htmlFor="drawer-length-mode" className="text-xs font-medium">
                    完结方式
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
                      <SelectItem value="auto_arc">通查通过后自动完结</SelectItem>
                      <SelectItem value="fixed">指定总章数…</SelectItem>
                    </SelectContent>
                  </Select>
                </div>

                {lengthMode === "fixed" ? (
                  <div className="flex items-center gap-2 border-t pt-2.5 sm:col-span-3">
                    <Label htmlFor="drawer-target-chapters" className="text-xs">
                      本次指定总续写章数（1–100）：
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
                      className="h-7 w-24 font-mono text-xs"
                    />
                  </div>
                ) : (
                  <p className="text-[11px] leading-relaxed text-muted-foreground sm:col-span-3">
                    常规轮按每轮 {Math.max(1, Math.min(10, Math.round(chaptersPerRound || 4)))} 章生成，末轮剧情可提前收束时允许少写；每轮完成后立即自动接续，直到全篇通查通过后完结。
                  </p>
                )}
              </div>

              {/* Quick Summary Jump Cards */}
              <div className="grid gap-2.5 sm:grid-cols-2">
                <button
                  type="button"
                  onClick={() => setActiveTab("requirements")}
                  className="flex cursor-pointer items-center justify-between rounded-xl border bg-background p-3.5 text-left transition-colors hover:bg-muted/30"
                >
                  <div className="space-y-0.5">
                    <div className="text-xs font-semibold">创作要求</div>
                    <p className="text-[11px] text-muted-foreground">
                      红线、必须保留、文风偏好与原著参照
                    </p>
                  </div>
                  <Badge variant="secondary" className="font-mono text-xs">
                    {requirementItems.length} 条
                  </Badge>
                </button>
                <button
                  type="button"
                  onClick={() => setActiveTab("direction")}
                  className="flex cursor-pointer items-center justify-between rounded-xl border bg-background p-3.5 text-left transition-colors hover:bg-muted/30"
                >
                  <div className="space-y-0.5">
                    <div className="text-xs font-semibold">创作方向</div>
                    <p className="text-[11px] text-muted-foreground">
                      大致走向、必写情节与收束目标
                    </p>
                  </div>
                  <Badge variant="secondary" className="font-mono text-xs">
                    {directionItems.length} 条
                  </Badge>
                </button>
              </div>

              {/* Legacy Migration Prompt & Preview */}
              {showMigrationPrompt && (
                <div className="space-y-3 rounded-xl border border-amber-500/35 bg-amber-500/5 p-3.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="space-y-0.5">
                      <div className="flex items-center gap-1.5 text-xs font-semibold text-amber-800 dark:text-amber-300">
                        <Sparkles className="size-3.5" />
                        检测到旧版红线或蓝图，可拆分为结构化条目
                      </div>
                      <p className="text-[11px] text-muted-foreground">
                        拆分仅在本地预览，你勾选并确认后才进入新配置；旧原文始终保留为补充说明。
                      </p>
                    </div>
                    {!migrationPreview && (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={loadingPreview || saving || disabled}
                        onClick={() => void handleLoadMigrationPreview()}
                      >
                        {loadingPreview ? "生成中…" : "预览拆分"}
                      </Button>
                    )}
                  </div>

                  {migrationPreview && (
                    <div className="space-y-3 rounded-lg border bg-background p-3">
                      {migrationPreview.requirementCandidates.length > 0 && (
                        <div className="space-y-1.5">
                          <div className="text-[11px] font-semibold text-muted-foreground">
                            建议迁入「创作要求」（{migrationPreview.requirementCandidates.length} 条）
                          </div>
                          <div className="space-y-1.5">
                            {migrationPreview.requirementCandidates.map((cand) => (
                              <label
                                key={cand.id}
                                className="flex cursor-pointer items-start gap-2 rounded-md border bg-muted/20 p-2 text-xs hover:bg-muted/40"
                              >
                                <Checkbox
                                  checked={selectedCandidateIds.has(cand.id)}
                                  onCheckedChange={() => toggleCandidate(cand.id)}
                                  className="mt-0.5"
                                />
                                <div className="min-w-0 flex-1 space-y-1">
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    <Badge variant="secondary" className="h-4 px-1.5 text-[10px]">
                                      {REQUIREMENT_KIND_META[cand.kind]?.label ?? cand.kind}
                                    </Badge>
                                    <Badge
                                      variant="outline"
                                      className={cn(
                                        "h-4 px-1.5 text-[10px]",
                                        cand.strength === "hard"
                                          ? "border-destructive/40 bg-destructive/10 text-destructive"
                                          : "text-muted-foreground",
                                      )}
                                    >
                                      {cand.strength === "hard" ? "硬要求" : "参考"}
                                    </Badge>
                                  </div>
                                  <p className="leading-relaxed text-foreground">{cand.content}</p>
                                </div>
                              </label>
                            ))}
                          </div>
                        </div>
                      )}

                      {migrationPreview.directionCandidates.length > 0 && (
                        <div className="space-y-1.5">
                          <div className="text-[11px] font-semibold text-muted-foreground">
                            建议迁入「创作方向」（{migrationPreview.directionCandidates.length} 条）
                          </div>
                          <div className="space-y-1.5">
                            {migrationPreview.directionCandidates.map((cand) => (
                              <label
                                key={cand.id}
                                className="flex cursor-pointer items-start gap-2 rounded-md border bg-muted/20 p-2 text-xs hover:bg-muted/40"
                              >
                                <Checkbox
                                  checked={selectedCandidateIds.has(cand.id)}
                                  onCheckedChange={() => toggleCandidate(cand.id)}
                                  className="mt-0.5"
                                />
                                <div className="min-w-0 flex-1 space-y-1">
                                  <div className="flex flex-wrap items-center gap-1.5">
                                    <Badge variant="secondary" className="h-4 px-1.5 text-[10px]">
                                      {DIRECTION_KIND_META[cand.kind]?.label ?? cand.kind}
                                    </Badge>
                                    <Badge
                                      variant="outline"
                                      className={cn(
                                        "h-4 px-1.5 text-[10px]",
                                        cand.strength === "hard"
                                          ? "border-destructive/40 bg-destructive/10 text-destructive"
                                          : "text-muted-foreground",
                                      )}
                                    >
                                      {cand.strength === "hard" ? "硬要求" : "参考"}
                                    </Badge>
                                  </div>
                                  <p className="leading-relaxed text-foreground">{cand.content}</p>
                                </div>
                              </label>
                            ))}
                          </div>
                        </div>
                      )}

                      {migrationPreview.requirementCandidates.length === 0 &&
                        migrationPreview.directionCandidates.length === 0 && (
                          <p className="text-xs text-muted-foreground">
                            未识别出可拆分的独立条目，旧原文将继续作为补充说明保留。
                          </p>
                        )}

                      <div className="flex items-center justify-end gap-2 pt-1">
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          onClick={() => setMigrationPreview(null)}
                        >
                          暂不迁入
                        </Button>
                        <Button type="button" size="sm" onClick={handleConfirmMigration}>
                          <Check className="size-3.5" />
                          确认迁入所选（{selectedCandidateIds.size}）
                        </Button>
                      </div>
                    </div>
                  )}
                </div>
              )}
            </>
          )}

          {/* Tab 2: Creation Requirements */}
          {activeTab === "requirements" && (
            <section className="space-y-3">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <p className="text-[11px] text-muted-foreground">
                  红线与必须保留按硬要求执行；文风偏好作参考；原著参照用于检索相关原著与记忆。点击条目可展开编辑。
                </p>
                {requirementItems.length > 0 && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-6 gap-1 px-2 text-[11px] text-muted-foreground"
                    onClick={() => {
                      const allOpen = filteredReqs.every((it) => expandedReqIds.has(it.id));
                      setExpandedReqIds(
                        allOpen ? new Set() : new Set(filteredReqs.map((it) => it.id)),
                      );
                    }}
                  >
                    <ChevronsDownUp className="size-3" />
                    {filteredReqs.length > 0 && filteredReqs.every((it) => expandedReqIds.has(it.id))
                      ? "全部收起"
                      : "全部展开"}
                  </Button>
                )}
              </div>

              <div className="flex flex-wrap gap-1.5">
                {REQUIREMENT_TEMPLATE_ORDER.map((kind) => {
                  const meta = REQUIREMENT_KIND_META[kind];
                  return (
                    <Button
                      key={kind}
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={saving || disabled}
                      onClick={() => addRequirementItem(kind)}
                      className="h-7 gap-1 px-2 text-xs"
                    >
                      <Plus className="size-3" />
                      {meta.label}
                    </Button>
                  );
                })}
              </div>

              {requirementItems.length >= 4 && (
                <div className="relative">
                  <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                  <Input
                    value={reqSearch}
                    onChange={(e) => setReqSearch(e.target.value)}
                    placeholder="筛选创作要求条目…"
                    aria-label="筛选创作要求"
                    className="h-7 pl-8 text-xs"
                  />
                </div>
              )}

              {requirementItems.length === 0 ? (
                <div className="rounded-lg border border-dashed py-6 text-center text-xs text-muted-foreground">
                  尚未添加创作要求条目，点击上方模板按钮快速新增。
                </div>
              ) : filteredReqs.length === 0 ? (
                <div className="rounded-lg border border-dashed py-6 text-center text-xs text-muted-foreground">
                  没有匹配的创作要求条目
                </div>
              ) : (
                <div className="space-y-1.5">
                  {filteredReqs.map((item) => {
                    const meta = REQUIREMENT_KIND_META[item.kind];
                    const isHard = item.strength === "hard";
                    const isExpanded = expandedReqIds.has(item.id);
                    const previewText =
                      item.content.trim() ||
                      (item.label?.trim() ? `（${item.label.trim()}）` : "点击填写内容…");
                    return (
                      <div
                        key={item.id}
                        className={cn(
                          "overflow-hidden rounded-lg border bg-background",
                          isHard && "border-destructive/30",
                        )}
                      >
                        <div className="flex items-center justify-between gap-2 px-2.5 py-2">
                          <button
                            type="button"
                            aria-expanded={isExpanded}
                            onClick={() => toggleReqExpand(item.id)}
                            className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left"
                          >
                            {isExpanded ? (
                              <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                            ) : (
                              <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
                            )}
                            <Badge variant="secondary" className="shrink-0 text-[10px]">
                              {meta.label}
                            </Badge>
                            <Badge
                              variant="outline"
                              className={cn(
                                "shrink-0 gap-0.5 px-1.5 text-[10px]",
                                isHard
                                  ? "border-destructive/40 bg-destructive/10 text-destructive"
                                  : "text-muted-foreground",
                              )}
                            >
                              {isHard ? "硬要求" : "参考"}
                            </Badge>
                            {item.kind === "custom" && item.label?.trim() && (
                              <span className="shrink-0 text-xs font-medium text-foreground">
                                {item.label.trim()}：
                              </span>
                            )}
                            <span
                              className={cn(
                                "truncate text-xs",
                                item.content.trim()
                                  ? "text-foreground/90"
                                  : "italic text-muted-foreground",
                              )}
                            >
                              {previewText}
                            </span>
                          </button>
                          <Button
                            type="button"
                            variant="ghost"
                            size="icon-sm"
                            aria-label="删除创作要求条目"
                            disabled={saving || disabled}
                            onClick={() => removeRequirementItem(item.id)}
                          >
                            <Trash2 className="size-3.5 text-muted-foreground" />
                          </Button>
                        </div>

                        {isExpanded && (
                          <div className="space-y-2 border-t bg-muted/15 px-3 py-2.5">
                            <div className="flex flex-wrap items-center gap-2">
                              {meta.locked ? (
                                <Badge
                                  variant="outline"
                                  className={cn(
                                    "gap-1 text-[11px]",
                                    isHard
                                      ? "border-destructive/40 bg-destructive/10 text-destructive"
                                      : "text-muted-foreground",
                                  )}
                                >
                                  {isHard ? <ShieldAlert className="size-3" /> : <Lock className="size-2.5 opacity-60" />}
                                  {isHard ? "硬要求（锁定）" : "参考（锁定）"}
                                </Badge>
                              ) : (
                                <button
                                  type="button"
                                  disabled={saving || disabled}
                                  onClick={() =>
                                    updateRequirementItem(item.id, {
                                      strength: isHard ? "reference" : "hard",
                                    })
                                  }
                                  className={cn(
                                    "inline-flex cursor-pointer items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium transition-colors",
                                    isHard
                                      ? "border-destructive/40 bg-destructive/10 text-destructive hover:bg-destructive/15"
                                      : "border-border bg-background text-muted-foreground hover:text-foreground",
                                  )}
                                  title="点击切换约束强度"
                                >
                                  <ArrowRightLeft className="size-2.5" />
                                  {isHard ? "硬要求（红线）" : "参考（点此升为红线）"}
                                </button>
                              )}
                              {item.kind === "custom" && (
                                <Input
                                  value={item.label ?? ""}
                                  disabled={saving || disabled}
                                  onChange={(e) =>
                                    updateRequirementItem(item.id, { label: e.target.value })
                                  }
                                  placeholder="自定义标题（选填）"
                                  className="h-6 w-40 bg-background px-2 text-xs"
                                />
                              )}
                            </div>
                            <Textarea
                              rows={3}
                              value={item.content}
                              disabled={saving || disabled}
                              onChange={(e) =>
                                updateRequirementItem(item.id, { content: e.target.value })
                              }
                              placeholder={meta.placeholder}
                              className="bg-background text-xs leading-relaxed"
                            />
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              )}
            </section>
          )}

          {/* Tab 3: Creation Direction */}
          {activeTab === "direction" && (
            <section className="space-y-3">
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <p className="text-[11px] text-muted-foreground">
                  只填已经想清楚的部分即可；必写情节与收束目标按硬要求核查，具体剧情由 AI 决定。点击条目可展开编辑。
                </p>
                {plan && directionItems.length > 0 && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-6 gap-1 px-2 text-[11px] text-muted-foreground"
                    onClick={() => {
                      const allOpen = filteredDirs.every((it) => expandedDirIds.has(it.id));
                      setExpandedDirIds(
                        allOpen ? new Set() : new Set(filteredDirs.map((it) => it.id)),
                      );
                    }}
                  >
                    <ChevronsDownUp className="size-3" />
                    {filteredDirs.length > 0 && filteredDirs.every((it) => expandedDirIds.has(it.id))
                      ? "全部收起"
                      : "全部展开"}
                  </Button>
                )}
              </div>

              {!plan ? (
                <div className="rounded-lg border border-dashed py-6 text-center text-xs text-muted-foreground">
                  先创建或选择一个方向后，即可配置该方向的创作方向条目。
                </div>
              ) : (
                <>
                  <div className="flex flex-wrap gap-1.5">
                    {DIRECTION_TEMPLATE_ORDER.map((kind) => {
                      const meta = DIRECTION_KIND_META[kind];
                      return (
                        <Button
                          key={kind}
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={saving || disabled}
                          onClick={() => addDirectionItem(kind)}
                          className="h-7 gap-1 px-2 text-xs"
                        >
                          <Plus className="size-3" />
                          {meta.label}
                        </Button>
                      );
                    })}
                  </div>

                  {directionItems.length >= 4 && (
                    <div className="relative">
                      <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
                      <Input
                        value={dirSearch}
                        onChange={(e) => setDirSearch(e.target.value)}
                        placeholder="筛选创作方向条目…"
                        aria-label="筛选创作方向"
                        className="h-7 pl-8 text-xs"
                      />
                    </div>
                  )}

                  {directionItems.length === 0 ? (
                    <div className="rounded-lg border border-dashed py-6 text-center text-xs text-muted-foreground">
                      尚未添加方向条目，点击上方模板按钮（如「大致走向」「必写情节」「收束目标」）新增。
                    </div>
                  ) : filteredDirs.length === 0 ? (
                    <div className="rounded-lg border border-dashed py-6 text-center text-xs text-muted-foreground">
                      没有匹配的创作方向条目
                    </div>
                  ) : (
                    <div className="space-y-1.5">
                      {filteredDirs.map((item) => {
                        const meta = DIRECTION_KIND_META[item.kind];
                        const isHard = item.strength === "hard";
                        const isExpanded = expandedDirIds.has(item.id);
                        const previewText =
                          item.content.trim() ||
                          (item.label?.trim() ? `（${item.label.trim()}）` : "点击填写内容…");
                        return (
                          <div
                            key={item.id}
                            className={cn(
                              "overflow-hidden rounded-lg border bg-background",
                              isHard && "border-destructive/30",
                            )}
                          >
                            <div className="flex items-center justify-between gap-2 px-2.5 py-2">
                              <button
                                type="button"
                                aria-expanded={isExpanded}
                                onClick={() => toggleDirExpand(item.id)}
                                className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 text-left"
                              >
                                {isExpanded ? (
                                  <ChevronDown className="size-3.5 shrink-0 text-muted-foreground" />
                                ) : (
                                  <ChevronRight className="size-3.5 shrink-0 text-muted-foreground" />
                                )}
                                <Badge variant="secondary" className="shrink-0 text-[10px]">
                                  {meta.label}
                                </Badge>
                                <Badge
                                  variant="outline"
                                  className={cn(
                                    "shrink-0 gap-0.5 px-1.5 text-[10px]",
                                    isHard
                                      ? "border-destructive/40 bg-destructive/10 text-destructive"
                                      : "text-muted-foreground",
                                  )}
                                >
                                  {isHard ? "硬要求" : "参考"}
                                </Badge>
                                {item.kind === "custom" && item.label?.trim() && (
                                  <span className="shrink-0 text-xs font-medium text-foreground">
                                    {item.label.trim()}：
                                  </span>
                                )}
                                <span
                                  className={cn(
                                    "truncate text-xs",
                                    item.content.trim()
                                      ? "text-foreground/90"
                                      : "italic text-muted-foreground",
                                  )}
                                >
                                  {previewText}
                                </span>
                              </button>
                              <Button
                                type="button"
                                variant="ghost"
                                size="icon-sm"
                                aria-label="删除创作方向条目"
                                disabled={saving || disabled}
                                onClick={() => removeDirectionItem(item.id)}
                              >
                                <Trash2 className="size-3.5 text-muted-foreground" />
                              </Button>
                            </div>

                            {isExpanded && (
                              <div className="space-y-2 border-t bg-muted/15 px-3 py-2.5">
                                <div className="flex flex-wrap items-center gap-2">
                                  {meta.locked ? (
                                    <Badge
                                      variant="outline"
                                      className={cn(
                                        "gap-1 text-[11px]",
                                        isHard
                                          ? "border-destructive/40 bg-destructive/10 text-destructive"
                                          : "text-muted-foreground",
                                      )}
                                    >
                                      {isHard ? <ShieldAlert className="size-3" /> : <Lock className="size-2.5 opacity-60" />}
                                      {isHard ? "硬要求（锁定）" : "参考（锁定）"}
                                    </Badge>
                                  ) : (
                                    <button
                                      type="button"
                                      disabled={saving || disabled}
                                      onClick={() =>
                                        updateDirectionItem(item.id, {
                                          strength: isHard ? "reference" : "hard",
                                        })
                                      }
                                      className={cn(
                                        "inline-flex cursor-pointer items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium transition-colors",
                                        isHard
                                          ? "border-destructive/40 bg-destructive/10 text-destructive hover:bg-destructive/15"
                                          : "border-border bg-background text-muted-foreground hover:text-foreground",
                                      )}
                                      title="点击切换约束强度"
                                    >
                                      <ArrowRightLeft className="size-2.5" />
                                      {isHard ? "硬要求（必写）" : "参考（点此升为必写）"}
                                    </button>
                                  )}
                                  {item.kind === "custom" && (
                                    <Input
                                      value={item.label ?? ""}
                                      disabled={saving || disabled}
                                      onChange={(e) =>
                                        updateDirectionItem(item.id, { label: e.target.value })
                                      }
                                      placeholder="自定义标题（选填）"
                                      className="h-6 w-40 bg-background px-2 text-xs"
                                    />
                                  )}
                                </div>
                                <Textarea
                                  rows={3}
                                  value={item.content}
                                  disabled={saving || disabled}
                                  onChange={(e) =>
                                    updateDirectionItem(item.id, { content: e.target.value })
                                  }
                                  placeholder={meta.placeholder}
                                  className="bg-background text-xs leading-relaxed"
                                />
                              </div>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  )}
                </>
              )}
            </section>
          )}

          {/* Tab 4: Advanced Guardrails & Legacy Notes */}
          {activeTab === "advanced" && (
            <div className="space-y-4">
              <div className="space-y-3 rounded-xl border bg-muted/20 p-3.5">
                <h3 className="text-xs font-semibold">高级护栏与字数设置</h3>
                <div className="space-y-2">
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
                </div>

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
                        <SelectItem value="error_only">仅自动修严重矛盾并复查（推荐）</SelectItem>
                        <SelectItem value="none">只标不自动修</SelectItem>
                        <SelectItem value="all">修订严重与警告并复查</SelectItem>
                      </SelectContent>
                    </Select>
                  </div>

                  <div className="space-y-1">
                    <Label htmlFor="drawer-maxcap" className="text-xs">
                      单次运行上限（章）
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

              {/* Legacy Supplemental Notes (Always preserved & readable) */}
              <details
                open={hasLegacyText}
                className="rounded-xl border bg-muted/15 p-3.5"
              >
                <summary className="flex cursor-pointer items-center gap-1.5 text-xs font-medium text-muted-foreground">
                  <FileText className="size-3.5" />
                  旧版补充说明（原文保留，可随时查阅）
                </summary>
                <div className="mt-3 space-y-3">
                  <div className="space-y-1">
                    <Label htmlFor="drawer-redline" className="text-xs font-medium">
                      原创作红线原文
                    </Label>
                    <Textarea
                      id="drawer-redline"
                      rows={3}
                      value={redline}
                      disabled={saving || disabled}
                      onChange={(e) => setRedline(e.target.value)}
                      placeholder="保留的旧版创作红线或全局补充说明…"
                      className="text-xs leading-relaxed"
                    />
                  </div>
                  <div className="space-y-1">
                    <Label htmlFor="drawer-blueprint" className="text-xs font-medium">
                      原长篇蓝图原文
                    </Label>
                    <Textarea
                      id="drawer-blueprint"
                      rows={4}
                      value={blueprint}
                      disabled={saving || disabled || !plan}
                      onChange={(e) => setBlueprint(e.target.value)}
                      placeholder={
                        plan ? "保留的旧版方向蓝图或补充说明…" : "先选择方向后可查阅或编辑。"
                      }
                      className="text-xs leading-relaxed"
                    />
                  </div>
                </div>
              </details>
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex shrink-0 items-center justify-end gap-2 border-t px-5 py-3">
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
