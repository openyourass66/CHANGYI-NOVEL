"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import { Compass, Plus, Sparkles, Trash2 } from "lucide-react";
import { notify } from "@/components/operation-prompt";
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
import {
  PLAN_STATUS_LABEL,
  PLAN_STATUS_TONE,
  formatPlanStartLabel,
  type AutoContinueOptions,
  type AutomaticContinuationProgress,
  type ContinuityIssueView,
  type ContinuationPlanView,
  type CreationSettingsView,
  type DraftChapterView,
  type LengthMode,
} from "@/lib/continuation-view";
import type { ChapterSummary } from "@/lib/chapters-view";
import type { ProfileView } from "@/lib/ai/profiles";
import type { RunStatusView } from "@/lib/ai/runner";
import type { TaskSummary } from "@/lib/ai/tasks/registry";
import type { ProposalView } from "@/lib/ai/types";
import type { MemoryEntryView } from "@/lib/memory-view";
import { toneClass } from "@/lib/domain";
import { api } from "@/bridge";
import { ProjectNav } from "@/components/projects/project-nav";
import { HistoryFork, type ForkOrigin } from "@/components/projects/project-fork";
import { CloudAuthorizeDialog } from "@/components/projects/cloud-authorize-dialog";
import { DirectionEditor } from "@/components/projects/direction-editor";
import { useAnalysisRun } from "@/components/projects/use-analysis-run";
import {
  ContinuationHeader,
  type WorkbenchSubTab,
} from "@/components/projects/continuation/continuation-header";
import { ContinuationProgressBar } from "@/components/projects/continuation/continuation-progress-bar";
import { ContinuationDraftsView } from "@/components/projects/continuation/continuation-drafts-view";
import { ContinuationOutlineView } from "@/components/projects/continuation/continuation-outline-view";
import { ContinuationReviewView } from "@/components/projects/continuation/continuation-review-view";
import {
  CreationSettingsDrawer,
  extractGuardrails,
} from "@/components/projects/continuation/creation-settings-drawer";

export function ContinuationPanel({
  projectId,
  projectName,
  origin,
  chapters = [],
  initialCreation = null,
  profiles,
  initialPlans,
  initialRun = null,
  hasMemory,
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
  tasks?: TaskSummary[];
  initialPlans: ContinuationPlanView[];
  initialRun?: RunStatusView | null;
  taskRuns?: Record<string, RunStatusView | null>;
  hasMemory: boolean;
  initialStage?: string | null;
  onExportText?: (fileName: string, text: string) => Promise<void>;
  onAutoContinue?: (options: AutoContinueOptions) => Promise<void>;
  automationActive?: boolean;
  automationProgress?: AutomaticContinuationProgress;
}) {
  const [profileId, setProfileId] = useState(
    () => profiles.find((p) => p.isDefault)?.id ?? profiles[0]?.id ?? "",
  );
  const [creation, setCreation] = useState<CreationSettingsView | null>(initialCreation);
  const [plans, setPlans] = useState<ContinuationPlanView[]>(initialPlans);
  const [selectedPlanId, setSelectedPlanId] = useState<string | null>(
    () =>
      initialPlans.find((p) => p.status === "active" && !p.isBranch)?.id ??
      initialPlans.find((p) => !p.isBranch)?.id ??
      initialPlans[0]?.id ??
      null,
  );

  const [subTab, setSubTab] = useState<WorkbenchSubTab>(() => {
    const first =
      initialPlans.find((p) => p.status === "active" && !p.isBranch) ??
      initialPlans.find((p) => !p.isBranch) ??
      initialPlans[0];
    if (first && first.draftCount === 0 && first.outline.length > 0) return "outline";
    return "drafts";
  });

  const [lengthMode, setLengthMode] = useState<LengthMode>("auto_arc");
  const [targetChapters, setTargetChapters] = useState(5);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [showHistory, setShowHistory] = useState(false);
  const [directionEditor, setDirectionEditor] = useState<{
    plan: ContinuationPlanView | null;
  } | null>(null);
  const [pendingDelete, setPendingDelete] = useState<ContinuationPlanView | null>(null);
  const [dismissedWorkflowId, setDismissedWorkflowId] = useState<string | null>(null);

  const [drafts, setDrafts] = useState<DraftChapterView[]>([]);
  const [draftsLoading, setDraftsLoading] = useState(false);
  const [draftsError, setDraftsError] = useState<string | null>(null);
  const [issues, setIssues] = useState<ContinuityIssueView[]>([]);
  const [branchMemories, setBranchMemories] = useState<MemoryEntryView[]>([]);
  const [proposals, setProposals] = useState<ProposalView[]>([]);
  const [focusDraftId, setFocusDraftId] = useState<string | null>(null);
  const [reloadKey, setReloadKey] = useState(0);

  const [savingWork, setSavingWork] = useState(false);
  const [workflowBusy, setWorkflowBusy] = useState(false);

  const guardrails = useMemo(() => extractGuardrails(creation), [creation]);

  const lastNumber = useMemo(() => {
    const ordered = chapters.every(
      (c, i) => c.normalizedIndex > (chapters[i - 1]?.normalizedIndex ?? 0),
    );
    return ordered ? chapters.at(-1)?.normalizedIndex ?? 0 : chapters.length;
  }, [chapters]);

  const historyPlans = useMemo(() => plans.filter((p) => p.isBranch), [plans]);
  const selectedPlan = useMemo(
    () => plans.find((p) => p.id === selectedPlanId) ?? plans.find((p) => !p.isBranch) ?? plans[0] ?? null,
    [plans, selectedPlanId],
  );
  const targetPlanId = selectedPlan?.id ?? null;

  useEffect(() => {
    setPlans(initialPlans);
    setCreation(initialCreation);
    setReloadKey((k) => k + 1);
  }, [initialPlans, initialCreation]);

  useEffect(() => {
    if (!automationProgress) return;
    const inProgress = ["running", "paused"].includes(automationProgress.status);
    if (inProgress && automationProgress.plan) {
      const updated = automationProgress.plan;
      setPlans((prev) => {
        const current = prev.find((plan) => plan.id === updated.id);
        if (current && current.version > updated.version) return prev;
        return [updated, ...prev.filter((plan) => plan.id !== updated.id)];
      });
    }
    if (inProgress && automationProgress.planId) {
      setSelectedPlanId(automationProgress.planId);
      setDismissedWorkflowId(null);
    }
    setReloadKey((k) => k + 1);
  }, [
    automationProgress?.id,
    automationProgress?.status,
    automationProgress?.step,
    automationProgress?.round,
    automationProgress?.plan?.version,
    automationProgress?.run?.id,
    automationProgress?.run?.progress.unitsDone,
  ]);

  const refreshPlans = useCallback(async () => {
    try {
      const res = await fetch(`/api/projects/${projectId}/plans`, { cache: "no-store" });
      const data = (await res.json()) as { plans?: ContinuationPlanView[] };
      if (data.plans) {
        setPlans(data.plans);
        if (!selectedPlanId && data.plans.length > 0) {
          setSelectedPlanId(
            data.plans.find((p) => p.status === "active" && !p.isBranch)?.id ??
              data.plans.find((p) => !p.isBranch)?.id ??
              data.plans[0].id,
          );
        }
      }
    } catch {
      // 刷新失败不打断主流程
    }
  }, [projectId, selectedPlanId]);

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
    onSettled: () => {
      void refreshPlans();
      setReloadKey((k) => k + 1);
    },
  });

  const runActive = taskActive || automationActive;

  useEffect(() => {
    setDrafts([]);
    setIssues([]);
    setBranchMemories([]);
    setProposals([]);
    setFocusDraftId(null);
  }, [projectId, targetPlanId]);

  useEffect(() => {
    if (!targetPlanId) return;
    let active = true;
    setDraftsLoading(true);
    setDraftsError(null);
    void Promise.all([
      fetch(`/api/projects/${projectId}/plans/${targetPlanId}/drafts`, { cache: "no-store" }).then(
        async (r) => {
          const d = (await r.json()) as { drafts?: DraftChapterView[]; error?: string };
          if (!r.ok || !d.drafts) throw new Error(d.error ?? "草稿加载失败");
          return d.drafts;
        },
      ),
      fetch(`/api/projects/${projectId}/issues`, { cache: "no-store" })
        .then((r) => r.json() as Promise<{ issues?: ContinuityIssueView[] }>)
        .then((d) => d.issues ?? [])
        .catch(() => [] as ContinuityIssueView[]),
      fetch(`/api/projects/${projectId}/memory`, { cache: "no-store" })
        .then((r) => r.json() as Promise<{ entries?: MemoryEntryView[] }>)
        .then((d) =>
          (d.entries ?? []).filter((e) => e.layer === "creation" && e.planId === targetPlanId),
        )
        .catch(() => [] as MemoryEntryView[]),
      fetch(`/api/projects/${projectId}/proposals`, { cache: "no-store" })
        .then((r) => r.json() as Promise<{ proposals?: ProposalView[] }>)
        .then((d) => d.proposals ?? [])
        .catch(() => [] as ProposalView[]),
    ])
      .then(([loadedDrafts, allIssues, scopedMemories, allProposals]) => {
        if (!active) return;
        const draftIdSet = new Set(loadedDrafts.map((d) => d.id));
        setDrafts(loadedDrafts);
        setIssues(allIssues.filter((i) => i.draftId && draftIdSet.has(i.draftId)));
        setBranchMemories(scopedMemories);
        setProposals(
          allProposals.filter(
            (p) => p.planId === targetPlanId || (p.draftId && draftIdSet.has(p.draftId)),
          ),
        );
      })
      .catch((e) => {
        if (active) setDraftsError(e instanceof Error ? e.message : "草稿加载失败");
      })
      .finally(() => {
        if (active) setDraftsLoading(false);
      });
    return () => {
      active = false;
    };
  }, [projectId, targetPlanId, reloadKey]);

  const openIssueCount = useMemo(
    () => issues.filter((i) => i.status === "open" || i.status === "accepted").length,
    [issues],
  );
  const errorIssueCount = useMemo(
    () =>
      issues.filter(
        (i) => i.severity === "error" && (i.status === "open" || i.status === "accepted"),
      ).length,
    [issues],
  );

  async function handleStartAutoContinue() {
    if (!selectedPlan || !onAutoContinue) return;
    try {
      await onAutoContinue({
        planId: selectedPlan.id,
        profileId,
        lengthMode,
        chaptersPerRound: guardrails.chaptersPerRound,
        targetChapters: lengthMode === "fixed" ? targetChapters : null,
        maxChaptersPerRun: guardrails.maxChaptersPerRun,
        autoFixMode: guardrails.autoFixMode,
        batchReview: guardrails.batchReview,
        batchMemory: guardrails.batchMemory,
        coreMemoryFirst: guardrails.coreMemoryFirst,
      });
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "启动自动续写失败");
    }
  }

  async function handleGenerateDirections() {
    if (!hasMemory && chapters.length === 0) {
      notify.error("请先导入原著或积累故事记忆。");
      return;
    }
    await startRun({ taskType: "direction", profileId });
  }

  async function handleGenerateOutline(opts: { append: boolean; stageNote?: string }) {
    if (!targetPlanId) return;
    await startRun({
      taskType: "outline",
      profileId,
      payload: {
        planId: targetPlanId,
        outlineMode: "auto",
        ...(opts.append ? { append: true, appendOutline: true } : {}),
        ...(opts.stageNote ? { stageNote: opts.stageNote, arcInstruction: opts.stageNote } : {}),
      },
    });
  }

  async function handleGenerateMissingDrafts() {
    if (!targetPlanId) return;
    await startRun({
      taskType: "draft",
      profileId,
      payload: { planId: targetPlanId },
    });
  }

  async function handleRegenerateDraft(draft: DraftChapterView) {
    if (!targetPlanId) return;
    await startRun({
      taskType: "draft",
      profileId,
      payload: { planId: targetPlanId, outlineIndex: draft.index },
    });
  }

  async function handleRunCheck(fullArc = false) {
    if (!targetPlanId) return;
    await startRun({
      taskType: "continuity-check",
      profileId,
      payload: {
        planId: targetPlanId,
        batchMode: guardrails.batchReview,
        ...(fullArc ? { fullArc: true } : {}),
      },
    });
  }

  async function handleRunDistillMemory() {
    if (!targetPlanId) return;
    await startRun({
      taskType: "draft-memory",
      profileId,
      payload: {
        planId: targetPlanId,
        batchMode: guardrails.batchMemory,
      },
    });
  }

  async function handleFixAll() {
    if (!targetPlanId) return;
    await startRun({
      taskType: "continuity-fix",
      profileId,
      payload: {
        planId: targetPlanId,
        severityFilter: "error_only",
        autoRecheck: true,
      },
    });
  }

  async function handleFixIssue(draftId: string, issueId: string) {
    if (!targetPlanId) return;
    await startRun({
      taskType: "continuity-fix",
      profileId,
      payload: {
        planId: targetPlanId,
        draftId,
        issueIds: [issueId],
        autoRecheck: true,
      },
    });
  }

  async function handleSaveWork() {
    if (!targetPlanId || savingWork) return;
    setSavingWork(true);
    try {
      const res = await fetch("/api/works/from-plan", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ projectId, planId: targetPlanId }),
      });
      const data = (await res.json()) as {
        work?: { id: string };
        addedChapters?: number;
        error?: string;
      };
      if (!res.ok || !data.work) throw new Error(data.error ?? "保存到作品库失败");
      const workId = data.work.id;
      setPlans((prev) => prev.map((plan) => plan.id === targetPlanId ? { ...plan, workId } : plan));
      const added = data.addedChapters ?? 0;
      if (added > 0) notify.success(`已保存 ${added} 章到作品库`);
      else notify.info("没有新增章节可保存。");
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "保存到作品库失败");
    } finally {
      setSavingWork(false);
    }
  }

  async function handleRemovePlan(plan: ContinuationPlanView) {
    setPendingDelete(null);
    try {
      const res = await fetch(`/api/projects/${projectId}/plans/${plan.id}`, {
        method: "DELETE",
      });
      if (!res.ok) {
        const data = (await res.json()) as { error?: string };
        throw new Error(data.error ?? "删除方向失败");
      }
      if (selectedPlanId === plan.id) setSelectedPlanId(null);
      await refreshPlans();
      notify.success("已删除该方向");
    } catch (e) {
      notify.error(e instanceof Error ? e.message : "删除方向失败");
    }
  }

  async function handleWorkflowAction(verb: "pause" | "resume") {
    if (!automationProgress) return;
    setWorkflowBusy(true);
    try {
      await api(`/api/workflows/${automationProgress.id}/${verb}`, "POST");
    } catch (e) {
      notify.error(String(e));
    } finally {
      setWorkflowBusy(false);
    }
  }

  const visibleWorkflow =
    automationProgress && automationProgress.id !== dismissedWorkflowId &&
    automationProgress.planId === targetPlanId
      ? automationProgress
      : null;

  const hasPendingMigration = Boolean(
    selectedPlan &&
      !selectedPlan.legacyMigrated &&
      ((selectedPlan.creationRequirement ?? creation?.requirement ?? "").trim().length > 0 ||
        (selectedPlan.summary ?? "").trim().length > 0),
  );

  return (
    <div className="mx-auto w-full max-w-7xl space-y-4 px-4 py-5 lg:px-6">
      <ProjectNav projectId={projectId} />

      <ContinuationHeader
        projectId={projectId}
        projectName={projectName}
        origin={origin}
        chapters={chapters}
        lastNumber={lastNumber}
        plans={plans}
        selectedPlan={selectedPlan}
        historyCount={historyPlans.length}
        showHistory={showHistory}
        onToggleHistory={() => setShowHistory((v) => !v)}
        onSelectPlan={(id) => {
          setSelectedPlanId(id);
        }}
        onNewDirection={() => setDirectionEditor({ plan: null })}
        onGenerateDirections={() => void handleGenerateDirections()}
        hasProfile={Boolean(profileId)}
        subTab={subTab}
        onSubTabChange={setSubTab}
        draftCount={drafts.length}
        outlineCount={selectedPlan?.outline.length ?? 0}
        errorIssueCount={errorIssueCount}
        totalOpenIssueCount={openIssueCount}
        savingWork={savingWork}
        savedWorkId={selectedPlan?.workId ?? null}
        onSaveWork={() => void handleSaveWork()}
        onOpenSettings={() => setSettingsOpen(true)}
        onStartAutoContinue={() => void handleStartAutoContinue()}
        hasPendingMigration={hasPendingMigration}
        disabled={runActive || busy}
      />

      {/* Dynamic Floating Progress Bar — Completely Hidden When Idle */}
      <ContinuationProgressBar
        workflow={visibleWorkflow}
        activeRun={hookRun}
        busy={busy || workflowBusy}
        onPauseWorkflow={() => void handleWorkflowAction("pause")}
        onResumeWorkflow={() => void handleWorkflowAction("resume")}
        onCancelRun={() => void cancel()}
        onResumeRun={() => void resume()}
        onFullArcReview={() => void handleRunCheck(true)}
        onContinueAfterCap={() => void handleStartAutoContinue()}
        onJumpToDraft={(draftId) => {
          setFocusDraftId(draftId);
          setSubTab("drafts");
        }}
        onOpenReview={() => setSubTab("review")}
        onDismiss={() => {
          if (automationProgress) setDismissedWorkflowId(automationProgress.id);
        }}
      />

      {/* Collapsible Historical Branches Panel */}
      {showHistory && historyPlans.length > 0 && (
        <Card>
          <CardContent className="space-y-3 py-4">
            <div className="flex items-center justify-between">
              <h2 className="text-sm font-semibold">历史中间起点分支（{historyPlans.length}）</h2>
              <Button variant="ghost" size="sm" onClick={() => setShowHistory(false)}>
                收起
              </Button>
            </div>
            <ul className="space-y-2">
              {historyPlans.map((plan) => (
                <li
                  key={plan.id}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg border bg-background px-3 py-2.5 text-xs"
                >
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium">{plan.direction}</span>
                    <Badge variant="outline" className={toneClass(PLAN_STATUS_TONE[plan.status])}>
                      {PLAN_STATUS_LABEL[plan.status]}
                    </Badge>
                    <span className="text-muted-foreground">{formatPlanStartLabel(plan)}</span>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <Button
                      variant="outline"
                      size="sm"
                      className="h-7 px-2 text-xs"
                      onClick={() => {
                        setSelectedPlanId(plan.id);
                        setShowHistory(false);
                      }}
                    >
                      打开查看
                    </Button>
                    <HistoryFork
                      projectId={projectId}
                      plan={plan}
                    />
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label={`删除 ${plan.direction}`}
                      disabled={runActive}
                      onClick={() => setPendingDelete(plan)}
                    >
                      <Trash2 className="size-3.5 text-muted-foreground" />
                    </Button>
                  </div>
                </li>
              ))}
            </ul>
          </CardContent>
        </Card>
      )}

      {/* Main Content Area: First-Screen Direct to Work */}
      {!selectedPlan ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-xl border border-dashed bg-card px-6 py-14 text-center">
          <Compass className="size-9 text-muted-foreground/60" />
          <div className="space-y-1">
            <h2 className="text-base font-semibold">先定一个续写方向，即可开始创作</h2>
            <p className="max-w-md text-xs text-muted-foreground">
              你可以自己填写构思与长篇蓝图，或让 AI 基于当前故事记忆推荐 3 个差异明显的候选方向。
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2 pt-1">
            <Button size="sm" disabled={runActive} onClick={() => setDirectionEditor({ plan: null })}>
              <Plus className="size-3.5" />
              新建续写方向
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={runActive || !profileId}
              onClick={() => void handleGenerateDirections()}
            >
              <Sparkles className="size-3.5" />
              AI 推荐 3 个候选方向
            </Button>
          </div>
        </div>
      ) : subTab === "drafts" ? (
        <ContinuationDraftsView
          projectId={projectId}
          projectName={projectName}
          plan={selectedPlan}
          drafts={drafts}
          issues={issues}
          loading={draftsLoading}
          error={draftsError}
          disabled={runActive || busy}
          focusDraftId={focusDraftId}
          onClearFocusDraft={() => setFocusDraftId(null)}
          onRegenerateDraft={(d) => void handleRegenerateDraft(d)}
          onGenerateMissingDrafts={() => void handleGenerateMissingDrafts()}
          onStartAutoContinue={() => void handleStartAutoContinue()}
          onJumpToReview={() => setSubTab("review")}
          onDraftUpdated={(updated) =>
            setDrafts((prev) => prev.map((d) => (d.id === updated.id ? updated : d)))
          }
          onExportText={onExportText}
        />
      ) : subTab === "outline" ? (
        <ContinuationOutlineView
          key={selectedPlan.id}
          projectId={projectId}
          plan={selectedPlan}
          drafts={drafts}
          chaptersPerRound={guardrails.chaptersPerRound}
          disabled={runActive || busy}
          onPlanUpdated={(updated) =>
            setPlans((prev) => prev.map((p) => (p.id === updated.id ? updated : p)))
          }
          onGenerateOutline={(opts) => void handleGenerateOutline(opts)}
          onOpenSettings={() => setSettingsOpen(true)}
        />
      ) : (
        <ContinuationReviewView
          key={selectedPlan.id}
          projectId={projectId}
          planId={selectedPlan.id}
          arcProgress={selectedPlan.arcProgress}
          planDone={selectedPlan.status === "done"}
          drafts={drafts}
          issues={issues}
          branchMemories={branchMemories}
          proposals={proposals}
          disabled={runActive || busy}
          onRunCheck={() => void handleRunCheck(false)}
          onRunFullArcCheck={() => void handleRunCheck(true)}
          onRunDistillMemory={() => void handleRunDistillMemory()}
          onFixAll={() => void handleFixAll()}
          onFixIssue={(draftId, issueId) => void handleFixIssue(draftId, issueId)}
          onJumpToDraft={(draftId) => {
            setFocusDraftId(draftId);
            setSubTab("drafts");
          }}
          onPlanUpdated={(updated) =>
            setPlans((prev) => prev.map((p) => (p.id === updated.id ? updated : p)))
          }
          onOpenSettings={() => setSettingsOpen(true)}
          onRefresh={() => setReloadKey((k) => k + 1)}
        />
      )}

      {/* Slide-over Creation Settings Drawer */}
      {settingsOpen && (
        <CreationSettingsDrawer
          key={targetPlanId}
          onClose={() => setSettingsOpen(false)}
          projectId={projectId}
          plan={selectedPlan}
          creation={creation}
          profiles={profiles}
          profileId={profileId}
          onProfileChange={setProfileId}
          lengthMode={lengthMode}
          onLengthModeChange={setLengthMode}
          targetChapters={targetChapters}
          onTargetChaptersChange={setTargetChapters}
          disabled={runActive}
          onSaved={(nextCreation, nextPlan) => {
            setCreation(nextCreation);
            if (nextPlan) {
              setPlans((prev) => prev.map((p) => (p.id === nextPlan.id ? nextPlan : p)));
            }
          }}
        />
      )}

      {/* Direction Editor Dialog */}
      {directionEditor && (
        <DirectionEditor
          projectId={projectId}
          plan={directionEditor.plan}
          onClose={() => setDirectionEditor(null)}
          onSaved={(saved, goToOutline) => {
            setPlans((prev) => [saved, ...prev.filter((p) => p.id !== saved.id)]);
            setSelectedPlanId(saved.id);
            if (goToOutline) setSubTab("outline");
            setDirectionEditor(null);
          }}
        />
      )}

      {/* Delete Plan Confirmation */}
      <AlertDialog
        open={Boolean(pendingDelete)}
        onOpenChange={(open) => {
          if (!open) setPendingDelete(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>删除续写方向？</AlertDialogTitle>
            <AlertDialogDescription>
              将删除「{pendingDelete?.direction}」及其章纲、草稿和本方向创作记忆，不影响原著章节与原著记忆。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>取消</AlertDialogCancel>
            <AlertDialogAction
              onClick={() => {
                if (pendingDelete) void handleRemovePlan(pendingDelete);
              }}
            >
              确认删除
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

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
