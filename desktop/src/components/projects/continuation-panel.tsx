"use client";

import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { notify } from "@/components/operation-prompt";
import {
  AlertTriangle,
  Check,
  ChevronDown,
  ChevronUp,
  Compass,
  FileText,
  Loader2,
  Pencil,
  Play,
  Plus,
  RotateCcw,
  Save,
  Trash2,
  X,
} from "lucide-react";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import {
  BRANCH_MODE_LABEL,
  PLAN_STATUS_LABEL,
  PLAN_STATUS_TONE,
  SOURCE_RELATION_LABEL,
  SOURCE_RELATION_TONE,
  formatPlanStartLabel,
  resolveChapterInput,
  summarizeRequirement,
} from "@/lib/continuation-view";
import type {
  BranchMode,
  ContinuityIssueView,
  ContinuationPlanView,
  CreationSettingsView,
  DraftChapterView,
  OutlineItem,
  OutlineSourceRelation,
  AutomaticContinuationProgress,
} from "@/lib/continuation-view";
import type { ChapterSummary } from "@/lib/chapters-view";
import type { ProfileView } from "@/lib/ai/profiles";
import type { RunStatusView } from "@/lib/ai/runner";
import type { TaskSummary } from "@/lib/ai/tasks/registry";
import { toneClass } from "@/lib/domain";
import { REQUIREMENT_HINT, requirementMet } from "@/lib/ai/requirements";
import { stageMetaOf, stageStatusOf } from "@/lib/ai/progress-view";
import { ProjectFork, type ForkOrigin } from "./project-fork";
import { ProjectNav } from "@/components/projects/project-nav";
import { CloudAuthorizeDialog } from "@/components/projects/cloud-authorize-dialog";
import { ContinuationResults } from "@/components/projects/continuation-results";
import { DraftEditor } from "@/components/projects/draft-editor";
import { DirectionEditor } from "@/components/projects/direction-editor";
import { StageRail, type Stage } from "@/components/projects/stage-rail";
import { RunStatusPanel } from "@/components/projects/run-status";
import { useAnalysisRun } from "@/components/projects/use-analysis-run";

const OUTLINE_COUNT_OPTIONS = [3, 5, 8, 10];

/** 这些步骤需要所选方向的草稿作为输入。 */
const DRAFT_STAGES = new Set(["draft", "continuity-check", "draft-memory"]);

/** 「已产出」的量词，按步骤给。 */
const PRODUCED_LABEL: Record<string, string> = {
  direction: "个方向",
  outline: "章",
  draft: "章",
  "continuity-check": "处问题",
  "continuity-fix": "章已修订",
  "draft-memory": "条提案",
};

type Editing = { planId: string; items: OutlineItem[] };

const CreationSettingsCard = memo(function CreationSettingsCard({
  projectId,
  chapters,
  initialCreation,
  hasMemory,
  runActive,
  defaultExpanded = true,
}: {
  projectId: string;
  chapters: ChapterSummary[];
  initialCreation: CreationSettingsView | null;
  hasMemory: boolean;
  runActive: boolean;
  defaultExpanded?: boolean;
}) {
  const [expanded, setExpanded] = useState(
    () => defaultExpanded || Boolean(initialCreation?.startChapterMissing),
  );
  const totalChapters = chapters.length;
  const lastChapter = chapters[totalChapters - 1] ?? null;
  const lastChapterId = lastChapter?.id ?? "";
  const initialIndex = useMemo(() => {
    if (!initialCreation?.startChapterId) return totalChapters - 1;
    const found = chapters.findIndex((c) => c.id === initialCreation.startChapterId);
    return found >= 0 ? found : totalChapters - 1;
  }, [chapters, initialCreation?.startChapterId, totalChapters]);
  const initialChapter = initialIndex >= 0 ? chapters[initialIndex] : lastChapter;
  const [chapterInput, setChapterInput] = useState(
    () => (initialIndex >= 0 ? String(initialIndex + 1) : ""),
  );
  const [requirement, setRequirement] = useState(
    () => initialCreation?.requirement ?? "",
  );
  const [branchMode, setBranchMode] = useState<BranchMode>(
    () => initialCreation?.branchMode ?? "follow_mainline",
  );
  const [savingCreation, setSavingCreation] = useState(false);
  const [savedCreation, setSavedCreation] = useState({
    startChapterId: initialChapter?.id ?? lastChapterId,
    requirement: initialCreation?.requirement ?? "",
    branchMode: (initialCreation?.branchMode ?? "follow_mainline") as BranchMode,
  });

  const {
    chapter: matchedChapter,
    ordinal: matchedOrdinal,
    matches: chapterMatches,
    error: chapterError,
  } = useMemo(
    () => resolveChapterInput(chapters, chapterInput),
    [chapters, chapterInput],
  );

  const effectiveStartId = matchedChapter?.id ?? "";
  const creationDirty =
    effectiveStartId !== savedCreation.startChapterId ||
    requirement !== savedCreation.requirement ||
    branchMode !== savedCreation.branchMode;

  async function saveCreationSettings() {
    if (!matchedChapter) {
      notify.error(chapterError ?? "请输入有效的创作起点序号或章名。");
      return;
    }
    if (requirement.length > 10000) {
      notify.error("创作要求最多 10,000 字。");
      return;
    }
    setSavingCreation(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/creation`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          startChapterId:
            matchedChapter.id === lastChapterId ? null : matchedChapter.id,
          requirement,
          branchMode,
        }),
      });
      const data = (await res.json()) as { creation?: CreationSettingsView; error?: string };
      if (!res.ok || !data.creation) throw new Error(data.error ?? "保存创作配置失败");
      const nextStart = data.creation.startChapterId ?? lastChapterId;
      const nextIdx = chapters.findIndex((c) => c.id === nextStart);
      const nextReq = data.creation.requirement ?? "";
      const nextMode: BranchMode = data.creation.branchMode === "free" ? "free" : "follow_mainline";
      setChapterInput(nextIdx >= 0 ? String(nextIdx + 1) : String(totalChapters));
      setRequirement(nextReq);
      setBranchMode(nextMode);
      setSavedCreation({ startChapterId: nextStart, requirement: nextReq, branchMode: nextMode });
      notify.success("已保存创作起点、分支模式与创作要求（将应用于之后新建的方向）");
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "保存创作配置失败");
    } finally {
      setSavingCreation(false);
    }
  }

  if (!expanded && !creationDirty) {
    return (
      <Card aria-label="创作起点与要求配置">
        <CardContent className="flex flex-wrap items-center justify-between gap-3 py-3.5">
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <span className="font-medium">创作配置</span>
              <span className="text-muted-foreground">
                起点：{matchedChapter && matchedOrdinal !== null
                  ? `第 ${matchedOrdinal} 章 · ${matchedChapter.rawTitle}${matchedChapter.id === lastChapterId ? "（末章）" : ""}`
                  : `末章（共 ${totalChapters} 章）`}
              </span>
              {matchedChapter && matchedChapter.id !== lastChapterId && (
                <Badge variant="outline" className="text-xs font-normal">
                  {BRANCH_MODE_LABEL[branchMode]}
                </Badge>
              )}
            </div>
            {requirement.trim() && (
              <p className="truncate text-xs text-muted-foreground">
                要求：{summarizeRequirement(requirement, 90)}
              </p>
            )}
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setExpanded(true)}
          >
            展开修改
            <ChevronDown className="size-4" aria-hidden />
          </Button>
        </CardContent>
      </Card>
    );
  }

  return (
    <Card aria-label="创作起点与要求配置">
      <CardContent className="space-y-4 py-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="space-y-1">
            <h2 className="text-sm font-medium">创作起点与创作要求</h2>
            <p className="text-xs text-muted-foreground">
              {branchMode === "follow_mainline"
                ? "起点及之前的原著剧情为不可推翻的硬事实；起点之后将尽量参照原著主线骨架与时间线推进，允许按创作要求局部微调或在间隙穿插原创。修改只影响之后新建的方向。"
                : "起点及之前的原著剧情为不可推翻的硬事实；起点之后原著仅供参考，可按创作要求自由改写或另起炉灶。修改只影响之后新建的方向。"}
            </p>
          </div>
          <div className="flex items-center gap-2">
            {!creationDirty && (
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => setExpanded(false)}
              >
                收起
                <ChevronUp className="size-4" aria-hidden />
              </Button>
            )}
            <Button
              size="sm"
              variant={creationDirty ? "default" : "outline"}
              disabled={
                savingCreation ||
                runActive ||
                !matchedChapter ||
                requirement.length > 10000
              }
              onClick={() => void saveCreationSettings()}
            >
              {savingCreation ? <Loader2 className="size-4 animate-spin" /> : <Save className="size-4" />}
              {creationDirty ? "保存配置" : "已保存"}
            </Button>
          </div>
        </div>
        {initialCreation?.startChapterMissing && (
          <p role="alert" className="text-xs text-warning">
            此前设置的创作起点章节已不存在，已回退到当前末章，请确认并重新保存。
          </p>
        )}
        <div className="grid gap-4 md:grid-cols-[minmax(0,320px)_minmax(0,1fr)]">
          <div className="min-w-0 space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="cn-start-chapter">创作起点（全书序号或章名）</Label>
              <span className="shrink-0 text-xs text-muted-foreground">
                共 {totalChapters} 章
              </span>
            </div>
            <div className="flex items-center gap-2">
              <Input
                id="cn-start-chapter"
                type="text"
                value={chapterInput}
                disabled={runActive || savingCreation}
                onChange={(e) => setChapterInput(e.target.value)}
                placeholder={`1–${totalChapters} 或输入卷名/章名`}
                className="min-w-0 flex-1"
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="shrink-0"
                disabled={
                  runActive ||
                  savingCreation ||
                  !lastChapter ||
                  matchedChapter?.id === lastChapterId
                }
                onClick={() => setChapterInput(String(totalChapters))}
              >
                末章
              </Button>
            </div>
            {matchedChapter && matchedOrdinal !== null ? (
              <p
                className="truncate text-xs text-muted-foreground"
                title={`${matchedChapter.volumeTitle ? `${matchedChapter.volumeTitle} · ` : ""}${matchedChapter.rawTitle}`}
              >
                对应章节：全书第 {matchedOrdinal} 章 ·{" "}
                {matchedChapter.volumeTitle ? `${matchedChapter.volumeTitle} · ` : ""}
                <span className="font-medium text-foreground">
                  {matchedChapter.rawTitle}
                </span>
                {matchedChapter.id === lastChapterId ? "（默认末章）" : ""}
              </p>
            ) : (
              <p role="alert" className="text-xs text-destructive">
                {chapterError}
              </p>
            )}
            {chapterMatches.length > 1 && (
              <div className="flex flex-wrap gap-1 pt-0.5">
                {chapterMatches.map((item) => (
                  <button
                    key={item.chapter.id}
                    type="button"
                    onClick={() => setChapterInput(String(item.ordinal))}
                    className="max-w-full truncate rounded border bg-muted/40 px-1.5 py-0.5 text-xs hover:bg-muted"
                  >
                    #{item.ordinal}{" "}
                    {item.chapter.volumeTitle ? `${item.chapter.volumeTitle}·` : ""}
                    {item.chapter.rawTitle}
                  </button>
                ))}
              </div>
            )}
            <p className="text-xs text-muted-foreground">
              多卷小说请按全书顺序（1–{totalChapters}）或直接搜卷名/章名定位。
            </p>
            <div className="space-y-1.5 pt-2">
              <Label>分支模式（中间起点生效）</Label>
              <div className="flex flex-wrap gap-2">
                <Button
                  type="button"
                  size="sm"
                  variant={branchMode === "follow_mainline" ? "default" : "outline"}
                  disabled={runActive || savingCreation}
                  onClick={() => setBranchMode("follow_mainline")}
                >
                  参照原著主线
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant={branchMode === "free" ? "default" : "outline"}
                  disabled={runActive || savingCreation}
                  onClick={() => setBranchMode("free")}
                >
                  自由分支
                </Button>
              </div>
              <p className="text-xs text-muted-foreground">
                {branchMode === "follow_mainline"
                  ? "按原著主线骨架推进，允许局部微调与间隙原创。"
                  : "起点后原著仅作参考，允许大幅改写或另起炉灶。"}
              </p>
            </div>
          </div>
          <div className="min-w-0 space-y-1.5">
            <div className="flex items-center justify-between gap-2">
              <Label htmlFor="cn-requirement">创作要求（可选）</Label>
              <span className="shrink-0 text-xs text-muted-foreground">
                {requirement.length} / 10000
              </span>
            </div>
            <Textarea
              id="cn-requirement"
              className="w-full min-w-0"
              rows={3}
              value={requirement}
              disabled={runActive || savingCreation}
              onChange={(e) => setRequirement(e.target.value)}
              placeholder="描述希望增加、修改或保留的剧情（例如：从第 20 章改写，主角不赴京而转向江南追查旧案；保留配角苏青的伏笔）。"
            />
          </div>
        </div>
        {!hasMemory && (
          <p className="text-xs text-muted-foreground">
            提示：当前尚未生成故事记忆，可直接凭起点前原文开始创作；先到「理解分析」抽取记忆有助于提升长篇一致性。
          </p>
        )}
      </CardContent>
    </Card>
  );
});

function EndingSettings({ projectId, initial, disabled }: { projectId: string; initial: string; disabled: boolean }) {
  const [saved, setSaved] = useState(initial);
  const [value, setValue] = useState(initial);
  const [saving, setSaving] = useState(false);
  async function save() {
    setSaving(true);
    try {
      const response = await fetch(`/api/projects/${projectId}/creation`, {
        method: "PATCH", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ requirement: value, startChapterId: null, branchMode: "free" }),
      });
      const result = await response.json();
      if (!response.ok || !result.creation) throw new Error(result.error || "保存失败");
      setSaved(result.creation.requirement);
      setValue(result.creation.requirement);
      notify.success("已保存创作要求，之后新建的方向将使用这些要求。");
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "保存失败");
    } finally {
      setSaving(false);
    }
  }
  return <Card aria-label="创作起点与要求配置">
    <CardContent className="space-y-3 py-4">
      <Label htmlFor="ending-requirement">创作要求（可选）</Label>
      <Textarea id="ending-requirement" value={value} disabled={saving || disabled} onChange={e => setValue(e.target.value)} />
      <div className="flex items-center justify-between gap-3">
        <p className="text-sm text-muted-foreground">要求只用于之后新建的方向，已有方向和草稿保持原有要求。</p>
        <Button disabled={saving || disabled || value === saved} onClick={() => void save()}>保存配置</Button>
      </div>
    </CardContent>
  </Card>;
}

export function ContinuationPanel({
  projectId,
  projectName,
  origin,
  chapters = [],
  initialCreation = null,
  profiles,
  tasks,
  initialPlans,
  initialRun = null,
  taskRuns: initialTaskRuns,
  hasMemory,
  initialStage,
  onExportText,
  onAutoContinue,
  automationActive = false,
  automationProgress,
}: {
  projectId: string;
  projectName: string;
  origin?: ForkOrigin;
  chapters?: ChapterSummary[];
  initialCreation?: CreationSettingsView | null;
  profiles: ProfileView[];
  tasks: TaskSummary[];
  initialPlans: ContinuationPlanView[];
  initialRun?: RunStatusView | null;
  taskRuns: Record<string, RunStatusView | null>;
  hasMemory: boolean;
  initialStage: string | null;
  onExportText?: (fileName: string, text: string) => Promise<void>;
  onAutoContinue?: (planId: string, profileId: string, outlineCount: number | null) => Promise<void>;
  automationActive?: boolean;
  automationProgress?: AutomaticContinuationProgress;
}) {
  const [profileId, setProfileId] = useState(
    () => profiles.find((p) => p.isDefault)?.id ?? profiles[0]?.id ?? "",
  );
  const [taskType, setTaskType] = useState(() => {
    if (initialStage === "continuity-fix") return "continuity-check";
    return initialStage ?? tasks[0]?.type ?? "direction";
  });
  const [outlineCount, setOutlineCount] = useState(5);
  const [outlineMode, setOutlineMode] = useState<"auto" | "manual">("auto");
  const [appendOutlineChoice, setAppendOutlineChoice] = useState(false);
  const [arcInstruction, setArcInstruction] = useState("");
  const [refStartInput, setRefStartInput] = useState("");
  const [refEndInput, setRefEndInput] = useState("");
  const [taskRuns, setTaskRuns] = useState(initialTaskRuns);

  const [plans, setPlans] = useState(initialPlans);
  const [selectedPlanId, setSelectedPlanId] = useState<string | null>(
    () =>
      initialPlans.find((p) => p.status === "active")?.id ?? initialPlans[0]?.id ?? null,
  );
  const [editing, setEditing] = useState<Editing | null>(null);
  const [actingPlan, setActingPlan] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [pendingDelete, setPendingDelete] = useState<ContinuationPlanView | null>(null);
  const [directionEditor, setDirectionEditor] = useState<{ plan: ContinuationPlanView | null } | null>(null);

  const [loadedDrafts, setDrafts] = useState<DraftChapterView[]>([]);
  const [loadedDraftKey, setLoadedDraftKey] = useState<string | null>(null);
  const [loadedDraftScope, setLoadedDraftScope] = useState<string | null>(null);
  const [loadedDraftError, setLoadedDraftError] = useState<string | null>(null);
  const [editingDraftId, setEditingDraftId] = useState<string | null>(null);
  const [editingDraftIssues, setEditingDraftIssues] = useState<ContinuityIssueView[]>([]);
  const [reloadKey, setReloadKey] = useState(0);
  const [previousData, setPreviousData] = useState({ plans: initialPlans, runs: initialTaskRuns });
  const [previousAutomation, setPreviousAutomation] = useState<AutomaticContinuationProgress | undefined>(undefined);
  if (previousData.plans !== initialPlans || previousData.runs !== initialTaskRuns) {
    setPreviousData({ plans: initialPlans, runs: initialTaskRuns });
    setPlans(initialPlans);
    setTaskRuns(initialTaskRuns);
    setReloadKey((value) => value + 1);
  }
  if (previousAutomation !== automationProgress) {
    setPreviousAutomation(automationProgress);
    if (automationProgress && (automationProgress.status === "running" || previousAutomation?.status === "running" || previousAutomation?.id !== automationProgress.id)) {
      if (automationProgress.plan) {
        const plan = automationProgress.plan;
        setPlans((previous) => [plan, ...previous.filter((item) => item.id !== plan.id)]);
      }
      if (automationProgress.status === "running") {
        if (automationProgress.currentTask) {
          setTaskType(automationProgress.currentTask === "continuity-fix" ? "continuity-check" : automationProgress.currentTask);
        }
        if (automationProgress.planId) setSelectedPlanId(automationProgress.planId);
      }
      if (previousAutomation?.run?.id !== automationProgress.run?.id || previousAutomation?.run?.progress.unitsDone !== automationProgress.run?.progress.unitsDone || previousAutomation?.status !== automationProgress.status) {
        setReloadKey((value) => value + 1);
      }
    }
  }

  const activeTask = tasks.find((t) => t.type === taskType) ?? tasks[0];
  const needsPlan = Boolean(activeTask?.requirement) && activeTask?.requirement !== "memory";
  const showOutlineCount = activeTask?.type === "outline";
  const showAutomaticCount = Boolean(onAutoContinue) && taskType === "direction";
  const isContinuityTask = activeTask?.type === "continuity-check";
  const isDraftMemoryTask = activeTask?.type === "draft-memory";
  const showDrafts = DRAFT_STAGES.has(taskType);

  const targetPlan = plans.find((p) => p.id === selectedPlanId) ?? null;
  const targetPlanId = targetPlan?.id ?? null;
  const draftScope = JSON.stringify([projectId, targetPlanId, taskType]);
  const draftRequestKey = JSON.stringify([projectId, targetPlanId, taskType, reloadKey]);
  const draftsLoading = showDrafts && Boolean(targetPlanId) && loadedDraftKey !== draftRequestKey;
  const draftsError = loadedDraftKey === draftRequestKey ? loadedDraftError : null;
  const drafts = loadedDraftScope === draftScope ? loadedDrafts : [];
  const editingDraft = drafts.find((d) => d.id === editingDraftId) ?? null;

  const refreshPlans = useCallback(async () => {
    try {
      const res = await fetch(`/api/projects/${projectId}/plans`, { cache: "no-store" });
      const data = (await res.json()) as { plans?: ContinuationPlanView[] };
      if (data.plans) setPlans(data.plans);
    } catch {
      // 刷新失败不打断主流程
    }
  }, [projectId]);

  const {
    run: hookRun,
    runActive: taskActive,
    busy,
    preview,
    authOpen,
    setAuthOpen,
    authorizing,
    start: startRun,
    confirmAuthorize,
    cancel,
    resume,
  } = useAnalysisRun({
    projectId,
    initialRun,
    onSettled: (settled) => {
      void refreshPlans();
      setTaskRuns((prev) => ({ ...prev, [settled.taskType]: settled }));
      setReloadKey((k) => k + 1);
    },
  });
  const runActive = taskActive || automationActive;

  useEffect(() => {
    if (!showDrafts || !targetPlanId) return;
    let active = true;
    (async () => {
      try {
        const res = await fetch(`/api/projects/${projectId}/plans/${targetPlanId}/drafts`, { cache: "no-store" });
        const data = (await res.json()) as { drafts?: DraftChapterView[]; error?: string };
        if (!res.ok || !data.drafts) throw new Error(data.error ?? "草稿加载失败");
        if (active) { setDrafts(data.drafts); setLoadedDraftKey(draftRequestKey); setLoadedDraftScope(draftScope); setLoadedDraftError(null); }
      } catch (error) {
        if (active) { setLoadedDraftError(error instanceof Error ? error.message : "草稿加载失败"); setLoadedDraftKey(draftRequestKey); }
      }
    })();
    return () => { active = false; };
  }, [showDrafts, draftRequestKey, draftScope, targetPlanId, projectId]);

  /** 某一步骤要展示的运行：进行中的那次优先，否则用该步骤的服务端最近一次。 */
  function matchesStageTask(runTask: string | null | undefined, stageKey: string): boolean {
    if (!runTask) return false;
    if (stageKey === "continuity-check") {
      return runTask === "continuity-check" || runTask === "continuity-fix";
    }
    return runTask === stageKey;
  }

  function runForStage(key: string): RunStatusView | null {
    if (automationProgress?.status === "running" && automationProgress.planId === targetPlanId && matchesStageTask(automationProgress.currentTask, key)) {
      const activeKey = automationProgress.currentTask ?? key;
      return automationProgress.run?.taskType === activeKey ? automationProgress.run : automationProgress.taskRuns?.[activeKey] ?? null;
    }
    const keys = key === "continuity-check" ? ["continuity-check", "continuity-fix"] : [key];
    const candidates = keys.flatMap((k) => [
      taskRuns[k],
      hookRun?.taskType === k ? hookRun : null,
      automationProgress?.taskRuns?.[k],
      automationProgress?.run?.taskType === k ? automationProgress.run : null,
    ]);
    return candidates.reduce<RunStatusView | null>((latest, candidate) => {
      if (!candidate || (candidate.payload.planId && candidate.payload.planId !== targetPlanId)) return latest;
      return !latest || candidate.createdAt >= latest.createdAt ? candidate : latest;
    }, null);
  }

  const requirementState = {
    hasMemory,
    planCount: plans.length,
    outlineCount: targetPlan?.outline.length ?? 0,
    draftCount: targetPlan?.draftCount ?? 0,
  };

  const stages: Stage[] = tasks.map((t) => {
    const stageRun = runForStage(t.type);
    const met = requirementMet(t.requirement, requirementState);
    const fallbackMeta =
      t.requirement === "plan"
        ? `共 ${plans.length} 个方向`
        : t.requirement === "outline"
          ? `当前方向 ${targetPlan?.outline.length ?? 0} 章纲`
          : t.requirement === "drafts"
            ? `当前方向 ${targetPlan?.draftCount ?? 0} 章草稿`
            : null;
    const automated = automationProgress?.planId === targetPlanId ? automationProgress : null;
    const automatedSteps = automated?.steps ?? [];
    const automatedIndices = automatedSteps
      .map((step, idx) => (matchesStageTask(step.taskType, t.type) ? idx : -1))
      .filter((idx) => idx >= 0);
    const automatedIndex = automatedIndices[0] ?? -1;
    const automatedLastIndex = automatedIndices[automatedIndices.length - 1] ?? -1;
    const authoritative = automated && (automated.status === "running" || !stageRun || stageRun.id === automated.taskRuns?.[stageRun.taskType]?.id);
    const currentAutomated = authoritative && matchesStageTask(automated.currentTask, t.type) && ["running", "failed", "stalled"].includes(automated.status);
    const saving = currentAutomated && automated.status === "running" && automatedSteps.length > 0 && (automated.step ?? 0) >= automatedSteps.length;
    const reused = authoritative && automatedIndex < 0 && ((t.type === "outline" && (targetPlan?.outline.length ?? 0) > 0) || (t.type === "draft" && (targetPlan?.draftCount ?? 0) > 0));
    const completedAutomatically = authoritative && automatedLastIndex >= 0 && automatedLastIndex < (automated.step ?? 0);
    const automaticStatus = saving ? "done" : currentAutomated ? automated.status === "running" ? "running" : automated.status === "failed" ? "failed" : "stalled" : completedAutomatically || reused ? "done" : null;
    return {
      key: t.type,
      label: t.type === "direction" ? "确定续写方向" : t.label,
      description: t.type === "direction" ? "自己填写构思，或让 AI 生成候选方向。" : t.description,
      status: automaticStatus ?? (t.type === "direction" && plans.length > 0 && !["running", "pending"].includes(stageRun?.status ?? "")
        ? "done" : stageStatusOf(stageRun)),
      meta: saving ? "已完成，正在保存作品…" : reused ? `复用已有${t.type === "outline" ? "章纲" : "草稿"}` : currentAutomated && !stageRun ? "准备执行…" : t.type === "direction" ? `共 ${plans.length} 个方向` : stageMetaOf(stageRun) ?? fallbackMeta,
      hint: t.type === "direction" || currentAutomated || completedAutomatically || reused ? null : met || !t.requirement ? null : REQUIREMENT_HINT[t.requirement],
    };
  });

  const activeStage = stages.find((s) => s.key === taskType);
  const displayRun = runForStage(taskType);
  const runActions =
    hookRun && displayRun?.id === hookRun.id
      ? { busy, onCancel: () => void cancel(), onResume: () => void resume() }
      : null;

  const effectiveAppendOutline = Boolean(
    showOutlineCount &&
      targetPlan &&
      (targetPlan.draftCount > 0 || (targetPlan.outline.length > 0 && appendOutlineChoice)),
  );
  const isFollowMainlinePlan = Boolean(
    targetPlan?.isBranch && (targetPlan.branchMode ?? "follow_mainline") === "follow_mainline",
  );
  const autoRefRange = useMemo(() => {
    if (!targetPlan || !isFollowMainlinePlan || chapters.length === 0) return null;
    const startOrd = targetPlan.startChapterId
      ? chapters.findIndex((c) => c.id === targetPlan.startChapterId) + 1
      : targetPlan.startChapterNumber ?? 0;
    if (startOrd <= 0 || startOrd >= chapters.length) return null;
    const minAfter = startOrd + 1;
    const base =
      effectiveAppendOutline && targetPlan.refEndChapterNumber
        ? targetPlan.refEndChapterNumber + 1
        : minAfter;
    const s = Math.min(Math.max(base, minAfter), chapters.length);
    const e = Math.min(s + 14, chapters.length);
    return { start: s, end: e, minAfter, maxAfter: chapters.length };
  }, [chapters, effectiveAppendOutline, isFollowMainlinePlan, targetPlan]);

  async function start() {
    if (needsPlan && !targetPlan) {
      notify.error("请先添加或生成一个续写方向。");
      return;
    }
    const parsedRefStart = refStartInput.trim() ? Number(refStartInput.trim()) : undefined;
    const parsedRefEnd = refEndInput.trim() ? Number(refEndInput.trim()) : undefined;
    if (
      showOutlineCount &&
      isFollowMainlinePlan &&
      ((parsedRefStart !== undefined && (!Number.isInteger(parsedRefStart) || parsedRefStart < 1)) ||
        (parsedRefEnd !== undefined && (!Number.isInteger(parsedRefEnd) || parsedRefEnd < 1)))
    ) {
      notify.error("对照原著起止章必须为正整数。");
      return;
    }
    if (
      showOutlineCount &&
      isFollowMainlinePlan &&
      parsedRefStart !== undefined &&
      parsedRefEnd !== undefined &&
      parsedRefEnd < parsedRefStart
    ) {
      notify.error("对照原著结束章不能小于起始章。");
      return;
    }
    await startRun({
      taskType,
      profileId,
      payload: needsPlan
        ? {
            planId: targetPlan!.id,
            ...(showOutlineCount
              ? {
                  ...(outlineMode === "auto"
                    ? { outlineMode: "auto" as const }
                    : { outlineCount, outlineMode: "manual" as const }),
                  ...(effectiveAppendOutline ? { appendOutline: true } : {}),
                  ...(effectiveAppendOutline && arcInstruction.trim()
                    ? { arcInstruction: arcInstruction.trim() }
                    : {}),
                  ...(isFollowMainlinePlan && parsedRefStart
                    ? { refStartChapter: parsedRefStart }
                    : {}),
                  ...(isFollowMainlinePlan && parsedRefEnd
                    ? { refEndChapter: parsedRefEnd }
                    : {}),
                }
              : {}),
          }
        : undefined,
    });
  }

  async function regenerateDraft(draft: DraftChapterView) {
    if (!targetPlanId) return;
    await startRun({
      taskType: "draft",
      profileId,
      payload: { planId: targetPlanId, outlineIndex: draft.index },
    });
  }

  async function fixContinuityAll() {
    if (!targetPlanId) return;
    await startRun({
      taskType: "continuity-fix",
      profileId,
      payload: { planId: targetPlanId },
    });
  }

  async function fixContinuityDraft(draftId: string, issueId?: string) {
    if (!targetPlanId) return;
    await startRun({
      taskType: "continuity-fix",
      profileId,
      payload: {
        planId: targetPlanId,
        draftId,
        ...(issueId ? { issueIds: [issueId] } : {}),
      },
    });
  }

  async function activate(id: string) {
    setActingPlan(id);
    setSelectedPlanId(id);
    try {
      if (onAutoContinue) {
        await onAutoContinue(id, profileId, outlineMode === "auto" ? null : outlineCount);
        await refreshPlans();
        return;
      }
      const res = await fetch(`/api/projects/${projectId}/plans/${id}/activate`, {
        method: "POST",
      });
      const data = (await res.json()) as { error?: string };
      if (!res.ok) throw new Error(data.error ?? "选定失败");
      await refreshPlans();
      notify.success("已选为当前续写方向");
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "选定失败");
    } finally {
      setActingPlan(null);
    }
  }

  async function removePlan(plan: ContinuationPlanView) {
    setPendingDelete(null);
    setActingPlan(plan.id);
    try {
      const res = await fetch(`/api/projects/${projectId}/plans/${plan.id}`, {
        method: "DELETE",
      });
      const data = (await res.json()) as { error?: string };
      if (!res.ok) throw new Error(data.error ?? "删除失败");
      if (editing?.planId === plan.id) setEditing(null);
      await refreshPlans();
      notify.success("已删除该方向");
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "删除失败");
    } finally {
      setActingPlan(null);
    }
  }

  function beginEdit(plan: ContinuationPlanView) {
    setSelectedPlanId(plan.id);
    setEditing({
      planId: plan.id,
      items: plan.outline.map((item) => ({ ...item, beats: [...item.beats] })),
    });
  }

  function updateItem(index: number, patch: Partial<OutlineItem>) {
    setEditing((prev) =>
      prev
        ? { ...prev, items: prev.items.map((it, i) => (i === index ? { ...it, ...patch } : it)) }
        : prev,
    );
  }

  function addItem() {
    setEditing((prev) =>
      prev
        ? {
            ...prev,
            items: [
              ...prev.items,
              {
                index: prev.items.length + 1,
                title: "",
                summary: "",
                beats: [],
                relatedThreads: [],
              },
            ],
          }
        : prev,
    );
  }

  function removeItem(index: number) {
    setEditing((prev) =>
      prev ? { ...prev, items: prev.items.filter((_, i) => i !== index) } : prev,
    );
  }

  async function saveOutline() {
    if (!editing) return;
    const items = editing.items.map((it) => ({ ...it, title: it.title.trim() }));
    if (items.some((it) => !it.title)) {
      notify.error("每一章都要有标题。");
      return;
    }
    setSaving(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/plans/${editing.planId}`, {
        method: "PATCH",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ outline: items }),
      });
      const data = (await res.json()) as { plan?: ContinuationPlanView; error?: string };
      if (!res.ok || !data.plan) throw new Error(data.error ?? "保存失败");
      const saved = data.plan;
      setPlans((prev) => prev.map((p) => (p.id === saved.id ? saved : p)));
      setEditing(null);
      notify.success("章纲已保存");
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "保存失败");
    } finally {
      setSaving(false);
    }
  }

  const blocked =
    needsPlan && !hasMemory && chapters.length === 0
      ? REQUIREMENT_HINT.memory
      : activeStage?.hint ?? null;

  return (
    <div className="mx-auto w-full max-w-7xl space-y-5 px-4 py-6 lg:px-6">
      <ProjectNav projectId={projectId} />
      <header className="space-y-1.5">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h1 className="text-2xl font-semibold tracking-tight">{projectName}</h1>
          <ProjectFork projectId={projectId} chapters={chapters} origin={origin} disabled={runActive || automationActive} />
        </div>
        <p className="text-sm text-muted-foreground">
          {onAutoContinue ? "配置模型和章数后，选定方向即可自动完成章纲、正文、检查与记忆提取。已有章纲和正文会保留。" : "确定续写方向 → 排章纲 → 写草稿 → 核对并提取记忆变化。方向可以自己填写，也可以由 AI 生成。"}
        </p>
      </header>

      {/* 创作起点与创作要求（独立 memo 卡片，避免输入时重渲染整页） */}
      {origin ? (
        <EndingSettings projectId={projectId} initial={initialCreation?.requirement ?? ""} disabled={runActive || automationActive} />
      ) : chapters.length > 0 && (
        <CreationSettingsCard
          projectId={projectId}
          chapters={chapters}
          initialCreation={initialCreation}
          hasMemory={hasMemory}
          runActive={runActive}
          defaultExpanded={plans.length === 0}
        />
      )}

      {/* 步骤轨 + 当前步骤配置 */}
      <Card>
        <CardContent className="space-y-4 py-5">
          <StageRail
            stages={stages}
            activeKey={taskType}
            onSelect={setTaskType}
            disabled={runActive}
          />

          <Separator />

          {taskType === "direction" && (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border bg-muted/20 p-4">
              <div className="space-y-1">
                <p className="text-sm font-medium">已经有续写构思？</p>
                <p className="text-xs text-muted-foreground">直接填写并保存，无需先生成候选方向。</p>
              </div>
              <Button variant="outline" disabled={runActive} onClick={() => setDirectionEditor({ plan: null })}>
                <Plus className="size-4" />自定义方向
              </Button>
            </div>
          )}

          <div className="grid gap-4 md:grid-cols-2">
            <div className="space-y-1.5">
              <span className="text-sm font-medium">{activeTask?.label}</span>
              <p className="text-xs text-muted-foreground">{activeTask?.description}</p>
            </div>

            <div className="min-w-0 space-y-1.5">
              <Label htmlFor="cn-profile">模型档案</Label>
              <Select value={profileId} onValueChange={setProfileId}>
                <SelectTrigger id="cn-profile" className="w-full min-w-0 max-w-full overflow-hidden">
                  <SelectValue placeholder="选择模型档案" />
                </SelectTrigger>
                <SelectContent>
                  {profiles.map((p) => (
                    <SelectItem key={p.id} value={p.id}>
                      {p.name} · {p.model}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              {profiles.length === 0 && (
                <p className="text-xs text-destructive">暂无模型档案，请先到「设置」新增。</p>
              )}
            </div>
          </div>

          {(needsPlan || showOutlineCount || showAutomaticCount) && (
            <div className="grid gap-4 md:grid-cols-2">
              {needsPlan && (
                <div className="space-y-1.5">
                  <Label htmlFor="cn-plan">目标方向</Label>
                  <Select
                    value={targetPlan?.id ?? ""}
                    onValueChange={(v) => setSelectedPlanId(v)}
                    disabled={plans.length === 0 || runActive}
                  >
                    <SelectTrigger id="cn-plan" className="w-full min-w-0 max-w-full overflow-hidden">
                      <SelectValue placeholder="尚无方向" />
                    </SelectTrigger>
                    <SelectContent>
                      {plans.map((p) => (
                        <SelectItem key={p.id} value={p.id}>
                          {PLAN_STATUS_LABEL[p.status]} · {p.direction.slice(0, 24)}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                  <p className="text-xs text-muted-foreground">
                    {showOutlineCount
                      ? targetPlan?.draftCount
                        ? `该方向已有 ${targetPlan.draftCount} 章草稿，将自动采用「追加下一篇章纲」模式，保留已有章纲与草稿并向后继续排章。`
                        : effectiveAppendOutline
                          ? `将保留已有 ${targetPlan?.outline.length ?? 0} 章章纲，并在其后追加新一篇章纲。`
                          : `章纲会覆盖写入该方向，并把它的版本号 +1${
                              targetPlan && targetPlan.outline.length > 0
                                ? `（当前已有 ${targetPlan.outline.length} 章，将被覆盖）`
                                : ""
                            }`
                      : isContinuityTask
                        ? "逐章核对这个方向的草稿，产出「待核对」的问题；重新检查会替换上一次的结果。"
                        : isDraftMemoryTask
                          ? "逐章对照记忆，提取草稿带来的新事件、人物变化与悬念进展，产出待确认的记忆提案。"
                          : "只生成还没有草稿的章；已有草稿的章请到下方草稿列表里单独重新生成。"}
                  </p>
                  {showOutlineCount && targetPlan && targetPlan.outline.length > 0 && targetPlan.draftCount === 0 && (
                    <div className="flex flex-wrap gap-2 pt-1">
                      <Button
                        type="button"
                        size="sm"
                        variant={!appendOutlineChoice ? "default" : "outline"}
                        disabled={runActive}
                        onClick={() => setAppendOutlineChoice(false)}
                      >
                        覆盖重排
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant={appendOutlineChoice ? "default" : "outline"}
                        disabled={runActive}
                        onClick={() => setAppendOutlineChoice(true)}
                      >
                        追加下一篇
                      </Button>
                    </div>
                  )}
                </div>
              )}

              {(showOutlineCount || showAutomaticCount) && (
                <div className="space-y-1.5">
                  <Label htmlFor="cn-count">续写章数</Label>
                  <Select
                    value={outlineMode}
                    onValueChange={(value) => setOutlineMode(value as "auto" | "manual")}
                    disabled={runActive}
                  >
                    <SelectTrigger id="cn-count" className="w-full min-w-0 max-w-full overflow-hidden">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem value="auto">智能推荐 · 按剧情规划</SelectItem>
                      <SelectItem value="manual">手动指定章数</SelectItem>
                    </SelectContent>
                  </Select>
                  {outlineMode === "manual" && <div className="space-y-2 pt-1"><Input aria-label="手动续写章数" type="number" min={1} max={30} step={1} value={outlineCount || ""} disabled={runActive} onChange={(event) => setOutlineCount(Number(event.target.value))} /><div className="flex flex-wrap gap-2">{OUTLINE_COUNT_OPTIONS.map((count) => <Button key={count} variant="outline" size="sm" disabled={runActive} onClick={() => setOutlineCount(count)}>{count} 章</Button>)}</div></div>}
                  <p className="text-xs text-muted-foreground">{outlineMode === "auto" ? "不用先决定章数，模型会依据方向与剧情安排合适篇幅，通常为 3–8 章。已有章纲时沿用章纲。" : "可指定 1–30 章。已有章纲时沿用章纲；需要调整时，可在生成章纲步骤编辑。"}</p>
                  {outlineMode === "manual" && (!Number.isInteger(outlineCount) || outlineCount < 1 || outlineCount > 30) && <p role="alert" className="text-xs text-destructive">请输入 1–30 之间的整数章数。</p>}
                </div>
              )}
            </div>
          )}

          {showOutlineCount && (isFollowMainlinePlan || effectiveAppendOutline) && (
            <div className="grid gap-4 rounded-lg border bg-muted/20 p-3.5 md:grid-cols-2">
              {isFollowMainlinePlan && (
                <div className="space-y-1.5">
                  <div className="flex items-center justify-between gap-2">
                    <Label>对照原著区间（全书序号，可选）</Label>
                    {targetPlan?.refEndChapterNumber && (
                      <span className="text-xs text-muted-foreground">
                        上次已对照至第 {targetPlan.refEndChapterNumber} 章
                      </span>
                    )}
                  </div>
                  <div className="flex items-center gap-2">
                    <Input
                      aria-label="对照原著起始章"
                      type="number"
                      min={autoRefRange?.minAfter ?? 1}
                      max={autoRefRange?.maxAfter ?? chapters.length}
                      value={refStartInput}
                      disabled={runActive}
                      onChange={(e) => setRefStartInput(e.target.value)}
                      placeholder={autoRefRange ? String(autoRefRange.start) : "起始章"}
                      className="min-w-0 flex-1"
                    />
                    <span className="text-xs text-muted-foreground">至</span>
                    <Input
                      aria-label="对照原著结束章"
                      type="number"
                      min={autoRefRange?.minAfter ?? 1}
                      max={autoRefRange?.maxAfter ?? chapters.length}
                      value={refEndInput}
                      disabled={runActive}
                      onChange={(e) => setRefEndInput(e.target.value)}
                      placeholder={autoRefRange ? String(autoRefRange.end) : "结束章"}
                      className="min-w-0 flex-1"
                    />
                  </div>
                  <p className="text-xs text-muted-foreground">
                    {autoRefRange
                      ? `留空则自动按顺序对照原著第 ${autoRefRange.start}–${autoRefRange.end} 章主线。`
                      : "指定本阶段主要参照的原著章节区间。"}
                  </p>
                </div>
              )}
              {effectiveAppendOutline && (
                <div className="space-y-1.5">
                  <Label htmlFor="cn-arc-instruction">本篇追加要求（可选）</Label>
                  <Textarea
                    id="cn-arc-instruction"
                    rows={2}
                    value={arcInstruction}
                    disabled={runActive}
                    onChange={(e) => setArcInstruction(e.target.value)}
                    placeholder="填写下一篇的阶段目标（例如：第二篇《少年旧梦》，承接重逢后回到原著下一卷主线并穿插通信过渡）。"
                  />
                </div>
              )}
            </div>
          )}

          {blocked && (
            <div className="flex items-start gap-2 rounded-md border border-warning/40 bg-warning/5 p-3 text-sm text-warning">
              <AlertTriangle className="mt-0.5 size-4 shrink-0" aria-hidden />
              <span>{blocked}（仍可启动，服务端会再次校验）。</span>
            </div>
          )}

          <div className="flex items-center justify-end gap-2">
            <Button
              onClick={() => void start()}
              disabled={
                busy ||
                runActive ||
                profiles.length === 0 ||
                (showOutlineCount && outlineMode === "manual" && (!Number.isInteger(outlineCount) || outlineCount < 1 || outlineCount > 30))
              }
            >
              {busy ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <Play className="size-4" />
              )}
              {taskType === "direction"
                ? "AI 生成候选方向"
                : effectiveAppendOutline
                  ? "追加下一篇章纲"
                  : `开始${activeTask?.label ?? "续写任务"}`}
            </Button>
          </div>
        </CardContent>
      </Card>

      {/* 运行状态（常驻） */}
      <RunStatusPanel
        taskLabel={displayRun?.taskLabel ?? activeTask?.label ?? "续写任务"}
        run={displayRun}
        producedLabel={PRODUCED_LABEL[displayRun?.taskType ?? taskType] ?? "项"}
        idleHint={
          automationProgress?.status === "running" && matchesStageTask(automationProgress.currentTask, taskType)
            ? automationProgress.currentTask === "continuity-fix"
              ? "正在自动修订严重与警告级连续性问题并复检，进度会自动更新。"
              : "自动续写正在准备本步骤，进度会自动更新。"
            : taskType === "direction"
            ? "可以添加自定义方向，或使用上方的 AI 生成候选方向。"
            : blocked
              ? `这个步骤还没有运行过。${blocked}。`
              : "这个步骤还没有运行过，配置好后点上面的「开始」。"
        }
        actions={runActions}
      />

      {taskType === "direction" && <Card aria-label="续写方向结果">
        <CardContent className="space-y-4 py-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <Compass className="size-4 text-muted-foreground" aria-hidden />
              <span className="font-medium">续写方向</span>
              <span className="text-sm text-muted-foreground">共 {plans.length} 个</span>
            </div>
            <div className="flex flex-wrap gap-2">
              <Button variant="outline" size="sm" disabled={runActive} onClick={() => setDirectionEditor({ plan: null })}>
                <Plus className="size-4" />自定义方向
              </Button>
              <Button variant="ghost" size="sm" onClick={() => void refreshPlans()}>
                <RotateCcw className="size-4" />
                刷新
              </Button>
            </div>
          </div>

          {plans.length === 0 ? (
            <div className="rounded-lg border border-dashed p-10 text-center">
              <p className="text-sm text-muted-foreground">
                还没有续写方向。可以直接填写自己的构思，也可以积累故事记忆后，让 AI 生成候选方向。
              </p>
              <Button className="mt-4" variant="outline" disabled={runActive} onClick={() => setDirectionEditor({ plan: null })}>
                <Plus className="size-4" />添加自定义方向
              </Button>
            </div>
          ) : (
            <ul role="list" className="space-y-3">
              {plans.map((plan) => {
                return (
                  <li key={plan.id} className="rounded-lg border bg-card">
                    <div className="space-y-2 p-4">
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge
                          variant="outline"
                          className={toneClass(PLAN_STATUS_TONE[plan.status])}
                        >
                          {PLAN_STATUS_LABEL[plan.status]}
                        </Badge>
                        <Badge variant="secondary" className="text-xs">
                          v{plan.version}
                        </Badge>
                        <Badge
                          variant="outline"
                          className={plan.isBranch ? toneClass("info") : "text-xs text-muted-foreground"}
                        >
                          {formatPlanStartLabel(plan)}
                        </Badge>
                        {plan.isBranch && (
                          <Badge
                            variant="outline"
                            className={toneClass((plan.branchMode ?? "follow_mainline") === "follow_mainline" ? "success" : "muted")}
                          >
                            {BRANCH_MODE_LABEL[plan.branchMode ?? "follow_mainline"]}
                          </Badge>
                        )}
                        {plan.isBranch && plan.refEndChapterNumber && (
                          <Badge variant="secondary" className="text-xs">
                            已对照原著至第 {plan.refEndChapterNumber} 章
                          </Badge>
                        )}
                      </div>

                      <p className="font-medium">{plan.direction}</p>
                      {plan.creationRequirement && (
                        <p className="rounded-md border bg-muted/30 px-3 py-2 text-xs text-muted-foreground">
                          <span className="font-medium text-foreground">创作要求：</span>
                          {summarizeRequirement(plan.creationRequirement, 140)}
                        </p>
                      )}
                      {plan.summary && (
                        <p className="text-sm whitespace-pre-wrap text-muted-foreground">
                          {plan.summary}
                        </p>
                      )}

                      {plan.relatedThreads.length > 0 && (
                        <div className="flex flex-wrap gap-1.5">
                          {plan.relatedThreads.map((t, i) => (
                            <Badge key={i} variant="outline" className="text-xs font-normal">
                              {t}
                            </Badge>
                          ))}
                        </div>
                      )}

                      <div className="flex flex-wrap items-center justify-end gap-2 pt-1">
                        <Button variant="ghost" size="sm" disabled={runActive || actingPlan === plan.id}
                          onClick={() => setDirectionEditor({ plan })}>
                          <Pencil className="size-4" />
                          {plan.outline.length > 0 || plan.draftCount > 0 ? "修改并另存" : "编辑方向"}
                        </Button>
                        {(plan.status !== "active" || onAutoContinue) && (
                          <Button
                            size="sm"
                            onClick={() => void activate(plan.id)}
                            disabled={actingPlan !== null || runActive}
                          >
                            {actingPlan === plan.id ? (
                              <Loader2 className="size-4 animate-spin" />
                            ) : (
                              <Check className="size-4" />
                            )}
                            {onAutoContinue ? (plan.draftCount > 0 ? "继续此方向的自动续写" : "选定此方向并开始续写") : "选定此方向"}
                          </Button>
                        )}
                        <Button
                          variant="ghost"
                          size="sm"
                          onClick={() => setPendingDelete(plan)}
                          disabled={actingPlan === plan.id}
                        >
                          <Trash2 className="size-4" />
                          删除
                        </Button>
                      </div>
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </CardContent>
      </Card>}

      {taskType === "outline" && <Card aria-label="章纲结果"><CardContent className="space-y-4 py-5">
        <h2 className="font-medium">所选方向的章纲</h2>
        {targetPlan?.isBranch && targetPlan.startChapterNumber && (
          <p className="rounded-md border border-primary/25 bg-primary/5 px-3 py-2 text-xs text-muted-foreground">
            当前为从第 {targetPlan.startChapterNumber} 章起步的创作分支（
            {BRANCH_MODE_LABEL[targetPlan.branchMode ?? "follow_mainline"]}
            {targetPlan.refEndChapterNumber
              ? ` · 已对照原著至第 ${targetPlan.refEndChapterNumber} 章`
              : ""}
            ），新章从第 {targetPlan.firstChapterNumber ?? targetPlan.startChapterNumber + 1} 章起编号（与原著后续章节编号重合属于独立分支的正常显示）。
          </p>
        )}
        {targetPlan ? (() => {
          const plan = targetPlan;
          const isEditing = editing?.planId === plan.id;
          return (<div className="space-y-3 border-t bg-muted/20 p-4">
            <div className="flex items-center justify-between">
              <span className="text-sm font-medium">章纲</span>
              {!isEditing && (
                <Button variant="outline" size="sm" onClick={() => beginEdit(plan)}>
                  <Pencil className="size-4" />
                  编辑章纲
                </Button>
              )}
            </div>

            {isEditing ? (
              <div className="space-y-3">
                {editing!.items.map((item, i) => (
                  <div key={i} className="space-y-2 rounded-md border bg-card p-3">
                    <div className="flex items-center gap-2">
                      <span className="text-sm text-muted-foreground">
                        第 {(plan.firstChapterNumber ?? 1) + i} 章
                      </span>
                      <Input
                        value={item.title}
                        onChange={(e) => updateItem(i, { title: e.target.value })}
                        placeholder="章标题"
                        aria-label={`第 ${(plan.firstChapterNumber ?? 1) + i} 章标题`}
                        className="flex-1"
                      />
                      <Button
                        variant="ghost"
                        size="icon"
                        onClick={() => removeItem(i)}
                        aria-label={`删除第 ${(plan.firstChapterNumber ?? 1) + i} 章`}
                      >
                        <X className="size-4" />
                      </Button>
                    </div>
                    {plan.isBranch && (
                      <div className="flex flex-wrap items-center gap-2">
                        <Select
                          value={item.sourceRelation ?? "none"}
                          onValueChange={(v) =>
                            updateItem(i, {
                              sourceRelation:
                                v === "none" ? undefined : (v as OutlineSourceRelation),
                            })
                          }
                        >
                          <SelectTrigger
                            aria-label={`第 ${(plan.firstChapterNumber ?? 1) + i} 章与原著关系`}
                            className="w-36"
                          >
                            <SelectValue placeholder="与原著关系" />
                          </SelectTrigger>
                          <SelectContent>
                            <SelectItem value="none">未标注</SelectItem>
                            <SelectItem value="follow">沿用原著</SelectItem>
                            <SelectItem value="adapt">微调原著</SelectItem>
                            <SelectItem value="original">间隙原创</SelectItem>
                          </SelectContent>
                        </Select>
                        <Input
                          value={item.originalChapterRef ?? ""}
                          onChange={(e) =>
                            updateItem(i, { originalChapterRef: e.target.value })
                          }
                          placeholder="对照原著章号（如 原著第144章，原创可留空）"
                          aria-label={`第 ${(plan.firstChapterNumber ?? 1) + i} 章对照原著`}
                          className="min-w-0 flex-1"
                        />
                      </div>
                    )}
                    <Textarea
                      value={item.summary}
                      onChange={(e) => updateItem(i, { summary: e.target.value })}
                      placeholder="本章走向"
                      aria-label={`第 ${(plan.firstChapterNumber ?? 1) + i} 章走向`}
                      rows={2}
                    />
                    <Textarea
                      value={item.beats.join("\n")}
                      onChange={(e) =>
                        updateItem(i, {
                          beats: e.target.value
                            .split("\n")
                            .map((b) => b.trim())
                            .filter(Boolean),
                        })
                      }
                      placeholder="关键节拍，一行一条"
                      aria-label={`第 ${(plan.firstChapterNumber ?? 1) + i} 章节拍`}
                      rows={3}
                    />
                  </div>
                ))}

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <Button variant="outline" size="sm" onClick={addItem}>
                    <Plus className="size-4" />
                    添加一章
                  </Button>
                  <div className="flex gap-2">
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => setEditing(null)}
                      disabled={saving}
                    >
                      取消
                    </Button>
                    <Button
                      size="sm"
                      onClick={() => void saveOutline()}
                      disabled={saving}
                    >
                      {saving ? (
                        <Loader2 className="size-4 animate-spin" />
                      ) : (
                        <Save className="size-4" />
                      )}
                      保存章纲
                    </Button>
                  </div>
                </div>
              </div>
            ) : plan.outline.length === 0 ? (
              <p className="text-sm text-muted-foreground">
                这个方向还没有章纲。选中「生成章纲」步骤即可为它排序接下来的章节。
              </p>
            ) : (
              <ol className="space-y-2">
                {plan.outline.map((item) => (
                  <li key={item.index} className="rounded-md border bg-card p-3">
                    <div className="flex flex-wrap items-center gap-2">
                      <p className="text-sm font-medium">
                        第 {item.chapterNumber ?? item.index} 章 · {item.title}
                      </p>
                      {item.sourceRelation && (
                        <Badge
                          variant="outline"
                          className={toneClass(SOURCE_RELATION_TONE[item.sourceRelation])}
                        >
                          {SOURCE_RELATION_LABEL[item.sourceRelation]}
                          {item.originalChapterRef ? ` · ${item.originalChapterRef}` : ""}
                        </Badge>
                      )}
                      {!item.sourceRelation && item.originalChapterRef && (
                        <Badge variant="outline" className="text-xs font-normal">
                          {item.originalChapterRef}
                        </Badge>
                      )}
                    </div>
                    {item.summary && (
                      <p className="mt-1 text-sm whitespace-pre-wrap text-muted-foreground">
                        {item.summary}
                      </p>
                    )}
                    {item.beats.length > 0 && (
                      <ul className="mt-2 space-y-0.5">
                        {item.beats.map((b, i) => (
                          <li
                            key={i}
                            className="text-xs text-muted-foreground before:mr-1.5 before:content-['·']"
                          >
                            {b}
                          </li>
                        ))}
                      </ul>
                    )}
                    {item.relatedThreads.length > 0 && (
                      <div className="mt-2 flex flex-wrap gap-1.5">
                        {item.relatedThreads.map((t, i) => (
                          <Badge
                            key={i}
                            variant="outline"
                            className="text-xs font-normal"
                          >
                            {t}
                          </Badge>
                        ))}
                      </div>
                    )}
                  </li>
                ))}
              </ol>
            )}
          </div>);
        })() : <p className="text-sm text-muted-foreground">请先在「确定续写方向」中添加方向。</p>}
      </CardContent></Card>}

      {taskType === "draft" && (
        <Card aria-label="草稿结果">
          <CardContent className="space-y-4 py-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex items-center gap-2">
                <FileText className="size-4 text-muted-foreground" aria-hidden />
                <span className="font-medium">续写草稿</span>
                <span className="text-sm text-muted-foreground">
                  {targetPlan
                    ? `方向「${targetPlan.direction.slice(0, 24)}」共 ${drafts.length} 章`
                    : "尚未选定方向"}
                </span>
              </div>
              {targetPlanId && (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => setReloadKey((k) => k + 1)}
                >
                  <RotateCcw className="size-4" />
                  刷新
                </Button>
              )}
            </div>

            {draftsLoading ? <p role="status" className="text-sm text-muted-foreground">正在加载草稿…</p> : draftsError ? <p role="alert" className="text-sm text-destructive">{draftsError}</p> : !targetPlan ? (
              <div className="rounded-lg border border-dashed p-10 text-center">
                <p className="text-sm text-muted-foreground">
                  先到上方生成并选定一个续写方向。
                </p>
              </div>
            ) : drafts.length === 0 ? (
              <div className="rounded-lg border border-dashed p-10 text-center">
                <p className="text-sm text-muted-foreground">
                  {targetPlan.outline.length === 0
                    ? "这个方向还没有章纲，请先运行「生成章纲」。"
                    : `章纲已有 ${targetPlan.outline.length} 章，选中「生成草稿」步骤即可逐章写出正文。`}
                </p>
              </div>
            ) : (
              <ul role="list" className="space-y-2">
                {drafts.map((d) => (
                  <li key={d.id} className="rounded-lg border bg-card p-4">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="font-medium">
                            第 {d.chapterNumber ?? d.index} 章 · {d.title || "（无标题）"}
                          </span>
                          <Badge variant="secondary" className="text-xs">
                            v{d.version}
                          </Badge>
                          <Badge variant="outline" className="text-xs font-normal">
                            {d.content.length} 字
                          </Badge>

                        </div>
                        <p className="line-clamp-2 text-sm text-muted-foreground">
                          {d.content.slice(0, 120)}
                        </p>
                      </div>
                      <div className="flex flex-wrap gap-2">
                        <Button variant="outline" size="sm" disabled={busy || runActive} onClick={() => void regenerateDraft(d)}>
                          <RotateCcw className="size-4" />重新生成
                        </Button>
                        <Button
                          variant="outline"
                          size="sm"
                          onClick={() => { setEditingDraftIssues([]); setEditingDraftId(d.id); }}
                        >
                          <Pencil className="size-4" />
                          阅读 / 编辑
                        </Button>
                      </div>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </CardContent>
        </Card>
      )}

      {(isContinuityTask || isDraftMemoryTask) && <ContinuationResults
        key={`${projectId}:${targetPlanId}:${taskType}`}
        projectId={projectId} planId={targetPlanId} drafts={drafts}
        kind={isContinuityTask ? "continuity" : "memory"} reloadKey={reloadKey}
        loadingDrafts={draftsLoading} draftsError={draftsError} disabled={runActive}
        onRefresh={() => setReloadKey((value) => value + 1)}
        onFixAll={isContinuityTask ? () => void fixContinuityAll() : undefined}
        onFixIssue={isContinuityTask ? (draftId, issueId) => void fixContinuityDraft(draftId, issueId) : undefined}
        onEditDraft={isContinuityTask ? (draftId, draftIssues) => { setEditingDraftIssues(draftIssues); setEditingDraftId(draftId); } : undefined}
      />}

      <AlertDialog
        open={pendingDelete !== null}
        onOpenChange={(o) => !o && setPendingDelete(null)}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>删除这个续写方向？</AlertDialogTitle>
            <AlertDialogDescription>
              「{pendingDelete?.direction}」及其章纲、草稿都会被删除，无法撤销。原文与记忆不受影响。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>取消</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              onClick={() => pendingDelete && void removePlan(pendingDelete)}
            >
              删除
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      {directionEditor && (
        <DirectionEditor projectId={projectId} plan={directionEditor.plan}
          onClose={() => setDirectionEditor(null)}
          onSaved={(saved, goToOutline) => {
            setPlans((prev) => [saved, ...prev.filter((p) => p.id !== saved.id).map((p) =>
              saved.status === "active" && p.status === "active" ? { ...p, status: "draft" as const } : p,
            )]);
            setSelectedPlanId(saved.id);
            setDirectionEditor(null);
            if (goToOutline) {
              if (onAutoContinue) {
                void activate(saved.id);
                return;
              }
              setEditing(null);
              setTaskType("outline");
              window.scrollTo({ top: 0, behavior: "smooth" });
            }
            notify.success(goToOutline ? "方向已保存并选定，请确认章纲配置后开始生成。" : "续写方向已保存");
          }} />
      )}

      {editingDraft && (
        <DraftEditor
          key={`${editingDraft.id}-${editingDraft.version}`}
          draft={editingDraft}
          open
          regenerating={runActive}
          issues={editingDraftIssues}
          onOpenChange={(o) => { if (!o) { setEditingDraftId(null); setEditingDraftIssues([]); } }}
          onSaved={(saved) => {
            setDrafts((prev) => prev.map((d) => (d.id === saved.id ? saved : d)));
            setReloadKey((k) => k + 1);
          }}
          onDeleted={(id) => {
            setDrafts((prev) => prev.filter((d) => d.id !== id));
            setEditingDraftId(null);
            setEditingDraftIssues([]);
          }}
          onRegenerate={() => void regenerateDraft(editingDraft)}
          onFixIssues={editingDraftIssues.length > 0 ? () => {
            const targetId = editingDraft.id;
            setEditingDraftId(null);
            setEditingDraftIssues([]);
            void fixContinuityDraft(targetId);
          } : undefined}
          onExportText={onExportText}
        />
      )}

      <CloudAuthorizeDialog
        open={authOpen}
        preview={preview}
        authorizing={authorizing}
        onOpenChange={setAuthOpen}
        onConfirm={() => void confirmAuthorize()}
      />
    </div>
  );
}
