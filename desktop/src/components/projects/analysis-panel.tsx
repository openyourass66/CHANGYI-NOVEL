"use client";

import { useCallback, useMemo, useState } from "react";
import Link from "@/compat/link";
import { notify } from "@/components/operation-prompt";
import {
  AlertTriangle,
  ArrowRight,
  BrainCircuit,
  Check,
  Cpu,
  Loader2,
  Play,
  RotateCcw,
  ShieldAlert,
  X,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { Textarea } from "@/components/ui/textarea";
import type { RunPreview } from "@/lib/ai/preview";
import { resolveChapterInput } from "@/lib/continuation-view";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  MEMORY_CATEGORY,
  MEMORY_STATUS,
  MEMORY_STATUS_TONE,
  toneClass,
  type Tone,
} from "@/lib/domain";
import type { ProfileView } from "@/lib/ai/profiles";
import type { RunStatusView } from "@/lib/ai/runner";
import type { TaskSummary } from "@/lib/ai/tasks/registry";
import type { ProposalKind, ProposalState, ProposalView } from "@/lib/ai/types";
import { REQUIREMENT_HINT, requirementMet } from "@/lib/ai/requirements";
import { stageStatusOf, stageMetaOf } from "@/lib/ai/progress-view";
import { ProjectNav } from "@/components/projects/project-nav";
import { CloudAuthorizeDialog } from "@/components/projects/cloud-authorize-dialog";
import { StageRail, type Stage } from "@/components/projects/stage-rail";
import { RunStatusPanel } from "@/components/projects/run-status";
import { useAnalysisRun } from "@/components/projects/use-analysis-run";

type ChapterOption = {
  id: string;
  index: number;
  normalizedIndex?: number;
  volumeTitle?: string | null;
  title: string;
  rawTitle?: string;
  charCount: number;
};

const PROPOSAL_KIND_LABEL: Record<ProposalKind, string> = {
  add: "新增",
  update: "更新",
  conflict: "冲突",
};
const PROPOSAL_KIND_TONE: Record<ProposalKind, Tone> = {
  add: "success",
  update: "info",
  conflict: "warning",
};

const PROPOSAL_STATE_LABEL: Record<ProposalState, string> = {
  pending: "待审阅",
  accepted: "已采纳",
  rejected: "已忽略",
  conflicted: "冲突待裁决",
};

const STATE_TABS: ProposalState[] = ["pending", "accepted", "rejected", "conflicted"];

export function AnalysisPanel({
  projectId,
  projectName,
  chapters,
  profiles,
  tasks,
  initialProposals,
  initialCounts,
  initialRun,
  taskRuns: initialTaskRuns,
  totalMemory,
  hasMemory,
  initialStage,
  analysisProfileId,
}: {
  projectId: string;
  projectName: string;
  chapters: ChapterOption[];
  profiles: ProfileView[];
  tasks: TaskSummary[];
  initialProposals: ProposalView[];
  initialCounts: Record<string, number>;
  initialRun: RunStatusView | null;
  /** 每个任务最近的运行，供步骤轨显示各步骤状态。 */
  taskRuns: Record<string, RunStatusView | null>;
  totalMemory: number;
  hasMemory: boolean;
  /** 恢复视图时要选中的步骤（最近一次运行的任务类型）。 */
  initialStage: string | null;
  /** 设置页指定的分析模型档案；为空时跟随默认档案。 */
  analysisProfileId?: string | null;
}) {
  const [profileId, setProfileId] = useState(() => {
    if (analysisProfileId && profiles.some((p) => p.id === analysisProfileId)) return analysisProfileId;
    return profiles.find((p) => p.isDefault)?.id ?? profiles[0]?.id ?? "";
  });
  const [taskType, setTaskType] = useState(() => {
    if (initialStage === "range-understanding") return "chapter-extract";
    if (initialStage && tasks.some((t) => t.type === initialStage)) return initialStage;
    return tasks[0]?.type ?? "chapter-extract";
  });
  const [mode, setMode] = useState<"all" | "range">(() =>
    initialStage === "range-understanding" ? "range" : "all",
  );
  const [rangeStartInput, setRangeStartInput] = useState("1");
  const [rangeEndInput, setRangeEndInput] = useState(() => String(chapters.length || 1));
  const [targetQuery, setTargetQuery] = useState("");
  const [targetPreview, setTargetPreview] = useState<RunPreview | null>(null);
  const [previewingTarget, setPreviewingTarget] = useState(false);
  const [taskRuns, setTaskRuns] = useState(initialTaskRuns);
  const [actionBusy, setActionBusy] = useState(false);

  const [proposals, setProposals] = useState(initialProposals);
  const [counts, setCounts] = useState(initialCounts);
  const [stateTab, setStateTab] = useState<ProposalState>(() => {
    if ((initialCounts.pending ?? 0) > 0) return "pending";
    if ((initialCounts.conflicted ?? 0) > 0) return "conflicted";
    if ((initialCounts.accepted ?? 0) > 0) return "accepted";
    return "pending";
  });
  const [acting, setActing] = useState<string | null>(null);

  const activeTask = tasks.find((t) => t.type === taskType) ?? tasks[0];
  const isTargetedTask = taskType === "targeted-understanding";
  const isChapterScope = activeTask?.scope === "chapter";
  const isRangeMode = isChapterScope && mode === "range";

  const refreshProposals = useCallback(async () => {
    try {
      const res = await fetch(`/api/projects/${projectId}/proposals`, { cache: "no-store" });
      const data = (await res.json()) as {
        proposals?: ProposalView[];
        counts?: Record<string, number>;
      };
      if (data.proposals) setProposals(data.proposals);
      if (data.counts) setCounts(data.counts);
    } catch {
      // 刷新失败不打断主流程
    }
  }, [projectId]);

  const {
    run: hookRun,
    runActive,
    busy: runBusy,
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
      void refreshProposals();
      setTaskRuns((prev) => ({ ...prev, [settled.taskType]: settled }));
    },
  });

  const busy = runBusy || actionBusy;

  /** 判断运行记录是否属于当前卡片（章节理解同时归属全书抽取与范围理解）。 */
  function matchesStage(runTaskType: string, stageKey: string): boolean {
    if (stageKey === "chapter-extract") {
      return runTaskType === "chapter-extract" || runTaskType === "range-understanding";
    }
    return runTaskType === stageKey;
  }

  /** 某一步骤要展示的运行：进行中的那次优先，否则用该步骤的服务端最近一次。 */
  function runForStage(key: string): RunStatusView | null {
    if (hookRun && matchesStage(hookRun.taskType, key)) return hookRun;
    if (key === "chapter-extract") {
      const candidates = [taskRuns["chapter-extract"], taskRuns["range-understanding"]].filter(
        (r): r is RunStatusView => Boolean(r),
      );
      if (candidates.length === 0) return null;
      return candidates.sort((a, b) => b.createdAt.localeCompare(a.createdAt))[0] ?? null;
    }
    return taskRuns[key] ?? null;
  }

  const requirementState = {
    hasMemory,
    planCount: 0,
    outlineCount: 0,
    draftCount: 0,
  };

  const stages: Stage[] = tasks.map((t) => {
    const stageRun = runForStage(t.type);
    const met = requirementMet(t.requirement, requirementState);
    const fallbackMeta =
      t.requirement === "memory"
        ? `已有 ${totalMemory} 条记忆`
        : t.type === "chapter-extract"
          ? "支持全书或指定区间"
          : t.type === "targeted-understanding"
            ? "按人物、事件或创作要求检索"
            : null;
    return {
      key: t.type,
      label: t.label,
      description: t.description,
      status: stageStatusOf(stageRun),
      meta: stageMetaOf(stageRun) ?? fallbackMeta,
      hint: met || !t.requirement ? null : REQUIREMENT_HINT[t.requirement],
    };
  });

  const activeStage = stages.find((s) => s.key === taskType);
  const displayRun = runForStage(taskType);
  // 只有被 hook 跟踪的那次运行才可取消/继续（服务端渲染的历史运行是只读的）。
  const runActions =
    hookRun && matchesStage(hookRun.taskType, taskType)
      ? { busy, onCancel: () => void cancel(), onResume: () => void resume() }
      : null;

  const normalizedChapters = useMemo(
    () =>
      chapters.map((c) => ({
        ...c,
        normalizedIndex: c.normalizedIndex ?? c.index,
        rawTitle: c.rawTitle ?? c.title,
      })),
    [chapters],
  );

  const startResolved = useMemo(
    () => resolveChapterInput(normalizedChapters, rangeStartInput),
    [normalizedChapters, rangeStartInput],
  );
  const endResolved = useMemo(
    () => resolveChapterInput(normalizedChapters, rangeEndInput),
    [normalizedChapters, rangeEndInput],
  );

  const rangeError = useMemo(() => {
    if (chapters.length === 0) return "项目尚无章节。";
    if (startResolved.error) return `起始章节：${startResolved.error}`;
    if (endResolved.error) return `结束章节：${endResolved.error}`;
    if (
      startResolved.ordinal !== null &&
      endResolved.ordinal !== null &&
      startResolved.ordinal > endResolved.ordinal
    ) {
      return `起始章节（第 ${startResolved.ordinal} 章）不能晚于结束章节（第 ${endResolved.ordinal} 章）。`;
    }
    return null;
  }, [chapters.length, startResolved, endResolved]);

  const selectedChapters = useMemo(() => {
    if (
      rangeError ||
      startResolved.ordinal === null ||
      endResolved.ordinal === null
    ) {
      return [];
    }
    return chapters.slice(startResolved.ordinal - 1, endResolved.ordinal);
  }, [chapters, rangeError, startResolved.ordinal, endResolved.ordinal]);

  const selectedChars = useMemo(
    () => selectedChapters.reduce((sum, c) => sum + c.charCount, 0),
    [selectedChapters],
  );

  /** 章节理解在指定范围模式下传入选中区间，全书模式不传区间。 */
  function scopeIds(): string[] | undefined {
    if (!isRangeMode) return undefined;
    return selectedChapters.map((c) => c.id);
  }

  async function previewTargeted() {
    const q = targetQuery.trim();
    if (!q) {
      notify.error("请输入检索目标（人物、事件或创作要求）。");
      return;
    }
    setPreviewingTarget(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/analysis/preview`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          taskType: "targeted-understanding",
          profileId,
          payload: { query: q },
        }),
      });
      const data = (await res.json()) as { preview?: RunPreview; error?: string };
      if (!res.ok || !data.preview) throw new Error(data.error ?? "预览失败");
      setTargetPreview(data.preview);
    } catch (error) {
      setTargetPreview(null);
      notify.error(error instanceof Error ? error.message : "预览失败");
    } finally {
      setPreviewingTarget(false);
    }
  }

  async function start() {
    if (isTargetedTask) {
      const q = targetQuery.trim();
      if (!q) {
        notify.error("请输入针对性理解的目标（人物、事件或创作要求）。");
        return;
      }
      await startRun({ taskType, profileId, payload: { query: q } });
      return;
    }
    const ids = scopeIds();
    if (isRangeMode) {
      if (rangeError || !ids || ids.length === 0) {
        notify.error(rangeError ?? "请选择有效的起止章节范围。");
        return;
      }
      await startRun({ taskType: "range-understanding", profileId, chapterIds: ids });
      return;
    }
    await startRun({ taskType, profileId, chapterIds: ids });
  }

  async function act(id: string, action: "accept" | "reject") {
    setActing(id);
    try {
      const res = await fetch(`/api/proposals/${id}/${action}`, { method: "POST" });
      const data = (await res.json()) as {
        proposal?: ProposalView;
        message?: string;
        error?: string;
      };
      if (!res.ok) throw new Error(data.error ?? "操作失败");
      if (data.message) notify.warning(data.message);
      else notify.success(action === "accept" ? "已采纳" : "已忽略");
      await refreshProposals();
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "操作失败");
    } finally {
      setActing(null);
    }
  }

  async function acceptAll() {
    setActionBusy(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/proposals/accept-all`, {
        method: "POST",
      });
      const data = (await res.json()) as {
        accepted?: number;
        conflicted?: number;
        error?: string;
      };
      if (!res.ok) throw new Error(data.error ?? "操作失败");
      notify.success(
        `已采纳 ${data.accepted ?? 0} 条${data.conflicted ? `，${data.conflicted} 条冲突待裁决` : ""}`,
      );
      await refreshProposals();
    } catch (error) {
      notify.error(error instanceof Error ? error.message : "操作失败");
    } finally {
      setActionBusy(false);
    }
  }

  const filteredProposals = proposals.filter((p) => p.state === stateTab);
  const blocked = activeStage?.hint ?? null;

  return (
    <div className="mx-auto w-full max-w-7xl space-y-5 px-4 py-6 lg:px-6">
      <ProjectNav projectId={projectId} />
      <header className="flex flex-wrap items-start justify-between gap-4">
        <div className="space-y-1.5">
          <h1 className="text-2xl font-semibold tracking-tight">{projectName}</h1>
          <p className="text-sm text-muted-foreground">
            按需提取原著记忆（全书、指定区间或针对性检索）；开启自动采纳时无冲突条目会直接入库，完成后可直接进入续写创作。
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="outline" size="sm" asChild>
            <Link href={`/projects/${projectId}/memory`}>
              <BrainCircuit className="size-4" aria-hidden />
              查看故事记忆（{totalMemory}）
            </Link>
          </Button>
          <Button size="sm" asChild>
            <Link href={`/projects/${projectId}/continuation`}>
              下一步：续写创作
              <ArrowRight className="size-4" aria-hidden />
            </Link>
          </Button>
        </div>
      </header>

      {/* 模式切换 + 当前配置 */}
      <Card>
        <CardContent className="space-y-4 py-5">
          <StageRail
            stages={stages}
            activeKey={taskType}
            onSelect={setTaskType}
            disabled={runActive}
            numbered={false}
          />

          <Separator />

          <div className="grid gap-4 md:grid-cols-2">
            <div className="space-y-1.5">
              <span className="text-sm font-medium">{activeTask?.label}</span>
              <p className="text-xs text-muted-foreground">{activeTask?.description}</p>
            </div>

            <div className="min-w-0 space-y-1.5">
              <Label htmlFor="an-profile">模型档案</Label>
              <Select value={profileId} onValueChange={setProfileId}>
                <SelectTrigger id="an-profile" className="w-full min-w-0 max-w-full overflow-hidden">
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

          {isChapterScope && (
            <div className="space-y-1.5">
              <Label>分析范围</Label>
              <div className="flex gap-2">
                <Button
                  type="button"
                  variant={mode === "all" ? "default" : "outline"}
                  size="sm"
                  onClick={() => setMode("all")}
                >
                  全部章节
                </Button>
                <Button
                  type="button"
                  variant={mode === "range" ? "default" : "outline"}
                  size="sm"
                  onClick={() => setMode("range")}
                >
                  指定范围
                </Button>
              </div>
              <p className="text-xs text-muted-foreground">
                {mode === "all"
                  ? `共 ${chapters.length} 章，约 ${chapters.reduce((s, c) => s + c.charCount, 0).toLocaleString()} 字`
                  : `已选 ${selectedChapters.length} 章，约 ${selectedChars.toLocaleString()} 字（仅发送所选区间，不发送范围外内容）`}
              </p>
            </div>
          )}

          {isRangeMode && (
            <div className="space-y-3 rounded-lg border bg-muted/20 p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="text-sm font-medium">
                  章节范围（共 {chapters.length} 章）
                </span>
                <div className="flex items-center gap-2 text-xs text-muted-foreground">
                  {!rangeError && startResolved.ordinal !== null && endResolved.ordinal !== null && (
                    <span>
                      已选全书第 {startResolved.ordinal}–{endResolved.ordinal} 章 · 共{" "}
                      {selectedChapters.length} 章 · 约 {selectedChars.toLocaleString()} 字
                    </span>
                  )}
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setRangeStartInput("1");
                      setRangeEndInput(String(chapters.length || 1));
                    }}
                  >
                    全书
                  </Button>
                </div>
              </div>

              <div className="grid gap-4 md:grid-cols-2">
                <div className="min-w-0 space-y-1.5">
                  <Label htmlFor="an-range-start">起始章节（全书序号或章名）</Label>
                  <Input
                    id="an-range-start"
                    type="text"
                    value={rangeStartInput}
                    disabled={runActive || busy}
                    onChange={(e) => setRangeStartInput(e.target.value)}
                    placeholder={`1–${chapters.length} 或输入卷名/章名`}
                  />
                  {startResolved.chapter && startResolved.ordinal !== null ? (
                    <p
                      className="truncate text-xs text-muted-foreground"
                      title={startResolved.chapter.rawTitle}
                    >
                      全书第 {startResolved.ordinal} 章 ·{" "}
                      {startResolved.chapter.volumeTitle ? `${startResolved.chapter.volumeTitle} · ` : ""}
                      <span className="font-medium text-foreground">
                        {startResolved.chapter.rawTitle}
                      </span>
                    </p>
                  ) : (
                    <p role="alert" className="text-xs text-destructive">
                      {startResolved.error}
                    </p>
                  )}
                  {startResolved.matches.length > 1 && (
                    <div className="flex flex-wrap gap-1 pt-0.5">
                      {startResolved.matches.map((item) => (
                        <button
                          key={item.chapter.id}
                          type="button"
                          onClick={() => setRangeStartInput(String(item.ordinal))}
                          className="max-w-full truncate rounded border bg-background px-1.5 py-0.5 text-xs hover:bg-muted"
                        >
                          #{item.ordinal}{" "}
                          {item.chapter.volumeTitle ? `${item.chapter.volumeTitle}·` : ""}
                          {item.chapter.rawTitle}
                        </button>
                      ))}
                    </div>
                  )}
                </div>

                <div className="min-w-0 space-y-1.5">
                  <Label htmlFor="an-range-end">结束章节（全书序号或章名）</Label>
                  <Input
                    id="an-range-end"
                    type="text"
                    value={rangeEndInput}
                    disabled={runActive || busy}
                    onChange={(e) => setRangeEndInput(e.target.value)}
                    placeholder={`1–${chapters.length} 或输入卷名/章名`}
                  />
                  {endResolved.chapter && endResolved.ordinal !== null ? (
                    <p
                      className="truncate text-xs text-muted-foreground"
                      title={endResolved.chapter.rawTitle}
                    >
                      全书第 {endResolved.ordinal} 章 ·{" "}
                      {endResolved.chapter.volumeTitle ? `${endResolved.chapter.volumeTitle} · ` : ""}
                      <span className="font-medium text-foreground">
                        {endResolved.chapter.rawTitle}
                      </span>
                    </p>
                  ) : (
                    <p role="alert" className="text-xs text-destructive">
                      {endResolved.error}
                    </p>
                  )}
                  {endResolved.matches.length > 1 && (
                    <div className="flex flex-wrap gap-1 pt-0.5">
                      {endResolved.matches.map((item) => (
                        <button
                          key={item.chapter.id}
                          type="button"
                          onClick={() => setRangeEndInput(String(item.ordinal))}
                          className="max-w-full truncate rounded border bg-background px-1.5 py-0.5 text-xs hover:bg-muted"
                        >
                          #{item.ordinal}{" "}
                          {item.chapter.volumeTitle ? `${item.chapter.volumeTitle}·` : ""}
                          {item.chapter.rawTitle}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              </div>

              {rangeError && (
                <p role="alert" className="text-xs text-destructive">
                  {rangeError}
                </p>
              )}
            </div>
          )}

          {isTargetedTask && (
            <div className="space-y-2.5 rounded-lg border bg-muted/20 p-4">
              <div className="flex items-center justify-between gap-2">
                <Label htmlFor="an-target-query">检索目标（人物、事件或创作要求）</Label>
                <span className="text-xs text-muted-foreground">
                  {targetQuery.length} / 2000
                </span>
              </div>
              <Textarea
                id="an-target-query"
                rows={3}
                value={targetQuery}
                disabled={runActive || busy}
                onChange={(e) => {
                  setTargetQuery(e.target.value);
                  setTargetPreview(null);
                }}
                placeholder="例如：林舟与青铜令牌的来历、苏青在江南的伏笔"
              />
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p className="text-xs text-muted-foreground">
                  系统会先在本地检索相关章节并按预算节选，只把命中片段发送给模型，不发送整本小说。
                </p>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={previewingTarget || runActive || !targetQuery.trim() || profiles.length === 0}
                  onClick={() => void previewTargeted()}
                >
                  {previewingTarget ? <Loader2 className="size-3.5 animate-spin" /> : null}
                  预览命中章节
                </Button>
              </div>
              {targetPreview && (
                <div className="space-y-1.5 rounded-md border bg-background p-3 text-xs">
                  <p className="font-medium">
                    预计命中 {targetPreview.chapterCount ?? 0} 章 · 节选 {targetPreview.totalChars} 字（预计提示约 {targetPreview.estimatedPromptChars} 字）
                  </p>
                  {targetPreview.matchedChapters && targetPreview.matchedChapters.length > 0 && (
                    <div className="flex flex-wrap gap-1.5">
                      {targetPreview.matchedChapters.map((label, i) => (
                        <Badge key={i} variant="secondary" className="text-xs font-normal">
                          {label}
                        </Badge>
                      ))}
                    </div>
                  )}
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
            <Button onClick={() => void start()} disabled={busy || runActive || profiles.length === 0}>
              {busy ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <Play className="size-4" />
              )}
              开始{isRangeMode ? "范围理解" : (activeTask?.label ?? "分析")}
            </Button>
          </div>
        </CardContent>
      </Card>

      {/* 运行状态（常驻，即使没跑过也显示状态说明） */}
      <RunStatusPanel
        taskLabel={displayRun?.taskLabel ?? activeTask?.label ?? "分析"}
        run={displayRun}
        producedLabel="条提案"
        idleHint={
          blocked
            ? `当前方式还没有运行记录。${blocked}。`
            : "当前方式还没有运行记录，配置好后点击上方开始按钮。"
        }
        actions={runActions}
      />

      {/* 提案审阅 */}
      <Card>
        <CardContent className="space-y-4 py-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <span className="font-medium">记忆提案</span>
              <span className="text-sm text-muted-foreground">
                共 {proposals.length} 条
              </span>
            </div>
            <div className="flex gap-2">
              <Button variant="outline" size="sm" onClick={() => void refreshProposals()}>
                <RotateCcw className="size-4" />
                刷新
              </Button>
              <Button
                size="sm"
                onClick={() => void acceptAll()}
                disabled={busy || (counts.pending ?? 0) === 0}
              >
                <Check className="size-4" />
                全部采纳
              </Button>
            </div>
          </div>

          <div className="flex flex-wrap gap-1.5">
            {STATE_TABS.map((s) => (
              <Button
                key={s}
                type="button"
                size="sm"
                variant={stateTab === s ? "default" : "outline"}
                aria-pressed={stateTab === s}
                onClick={() => setStateTab(s)}
              >
                {PROPOSAL_STATE_LABEL[s]}
                <span className="ml-1 text-xs opacity-70">{counts[s] ?? 0}</span>
              </Button>
            ))}
          </div>

          {filteredProposals.length === 0 ? (
            <div className="rounded-lg border border-dashed p-10 text-center">
              <p className="text-sm text-muted-foreground">
                {proposals.length === 0
                  ? "还没有提案。开始一次分析后，模型产出的记忆提案会出现在这里。"
                  : `没有「${PROPOSAL_STATE_LABEL[stateTab]}」的提案。`}
              </p>
            </div>
          ) : (
            <ul role="list" className="space-y-2">
              {filteredProposals.map((p) => (
                <li key={p.id} className="rounded-lg border bg-card p-4">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge variant="outline" className={toneClass(PROPOSAL_KIND_TONE[p.kind])}>
                      {PROPOSAL_KIND_LABEL[p.kind]}
                    </Badge>
                    <Badge variant="secondary" className="text-xs">
                      {MEMORY_CATEGORY[p.category]}
                    </Badge>
                    <Badge
                      variant="outline"
                      className={toneClass(MEMORY_STATUS_TONE[p.status] ?? "muted")}
                    >
                      {MEMORY_STATUS[p.status]}
                    </Badge>
                    <span className="font-medium">{p.title || p.key || "（无标题）"}</span>
                    <Badge
                      variant="outline"
                      className={p.layer === "creation" ? toneClass("info") : "text-xs font-normal text-muted-foreground"}
                    >
                      {p.layer === "creation"
                        ? p.planTitle
                          ? `创作记忆 · ${p.planTitle}`
                          : "创作记忆"
                        : "原著记忆"}
                    </Badge>
                    {p.draftLabel && (
                      <Badge variant="outline" className="text-xs font-normal">
                        来自续写草稿 · {p.draftLabel}
                      </Badge>
                    )}
                  </div>

                  <p className="mt-2 line-clamp-4 text-sm whitespace-pre-wrap text-muted-foreground">
                    {p.content}
                  </p>

                  {p.citations.length > 0 && (
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {p.citations.map((c, i) => (
                        <Badge key={i} variant="outline" className="text-xs font-normal">
                          第 {c.chapterIndex} 章
                          {c.excerpt ? `：${c.excerpt.slice(0, 18)}…` : ""}
                        </Badge>
                      ))}
                    </div>
                  )}

                  {p.state === "conflicted" && p.reason && (
                    <p className="mt-2 flex items-center gap-1.5 text-xs text-warning">
                      <ShieldAlert className="size-3.5" aria-hidden />
                      {p.reason}（请到记忆工作台人工裁决）
                    </p>
                  )}

                  {p.state === "pending" && (
                    <div className="mt-3 flex justify-end gap-2">
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => void act(p.id, "reject")}
                        disabled={acting === p.id}
                      >
                        <X className="size-4" />
                        忽略
                      </Button>
                      <Button
                        size="sm"
                        onClick={() => void act(p.id, "accept")}
                        disabled={acting === p.id}
                      >
                        {acting === p.id ? (
                          <Loader2 className="size-4 animate-spin" />
                        ) : (
                          <Check className="size-4" />
                        )}
                        采纳
                      </Button>
                    </div>
                  )}
                </li>
              ))}
            </ul>
          )}
        </CardContent>
      </Card>

      <CloudAuthorizeDialog
        open={authOpen}
        preview={preview}
        authorizing={authorizing}
        onOpenChange={setAuthOpen}
        onConfirm={() => void confirmAuthorize()}
      />

      {profiles.length === 0 && (
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground">
          <Cpu className="size-3.5" aria-hidden />
          本地模型（Ollama / LM Studio）请求不会离开本机；云端模型需逐次授权。
        </p>
      )}
    </div>
  );
}
