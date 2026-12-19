"use client";

import { AlertTriangle, CheckCircle2, Pause, Play, Sparkles, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { taskLabels, workflowProgress } from "@/workflow-progress";
import type { AutomaticContinuationProgress } from "@/lib/continuation-view";
import type { RunStatusView } from "@/lib/ai/runner";

export function ContinuationProgressBar({
  workflow,
  activeRun,
  busy,
  onPauseWorkflow,
  onResumeWorkflow,
  onCancelRun,
  onResumeRun,
  onFullArcReview,
  onContinueAfterCap,
  onDismiss,
}: {
  workflow?: AutomaticContinuationProgress | null;
  activeRun?: RunStatusView | null;
  busy: boolean;
  onPauseWorkflow?: () => void;
  onResumeWorkflow?: () => void;
  onCancelRun?: () => void;
  onResumeRun?: () => void;
  onFullArcReview?: () => void;
  onContinueAfterCap?: () => void;
  onDismiss?: () => void;
}) {
  const showWorkflow =
    workflow &&
    (workflow.status === "running" ||
      workflow.status === "paused" ||
      workflow.status === "failed" ||
      workflow.status === "stalled" ||
      (workflow.status === "done" &&
        (workflow.stopReason === "concluded" || workflow.stopReason === "safety_cap")));

  const showSingleRun =
    !showWorkflow &&
    activeRun &&
    (activeRun.status === "pending" ||
      activeRun.status === "running" ||
      activeRun.status === "failed" ||
      activeRun.status === "stalled");

  if (!showWorkflow && !showSingleRun) {
    return null;
  }

  if (showWorkflow && workflow) {
    const isRunning = workflow.status === "running";
    const isPaused = workflow.status === "paused";
    const isFailed = workflow.status === "failed" || workflow.status === "stalled";
    const isDone = workflow.status === "done";
    const progress = workflowProgress({ ...workflow, kind: "continue" });
    const { total, done, percent: pct, stages, currentIndex, saving } = progress;
    const run = workflow.run;
    const taskName = taskLabels[workflow.currentTask ?? ""] ?? "自动续写";
    const roundPrefix = workflow.round ? `第 ${workflow.round} 轮 · ` : "";
    const detail = run?.taskType === workflow.currentTask && run?.progress.currentLabel
      ? `：${run.progress.currentLabel}`
      : "";

    const title = isRunning
      ? saving ? "正在保存到作品库" : `${roundPrefix}${taskName}进行中${detail}`
      : isPaused
        ? `自动续写已暂停，已保留 ${workflow.generatedInRun ?? 0} 章进度`
        : isDone && workflow.stopReason === "safety_cap"
          ? `已达单次安全上限（${workflow.maxChaptersPerRun ?? 30} 章）并保存断点`
          : isDone && workflow.stopReason === "concluded"
            ? "本篇已按蓝图自然收束并保存"
            : workflow.status === "stalled"
              ? "自动续写已中断，可从断点继续"
              : `自动续写暂停：${run?.error ?? "发生错误，可重试未完成部分"}`;

    return (
      <div
        role="status"
        aria-live="polite"
        className="rounded-xl border bg-card px-4 py-3 shadow-xs"
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 flex-1 items-center gap-3">
            {isRunning ? (
              <span className="size-2.5 shrink-0 animate-pulse rounded-full bg-primary" />
            ) : isDone ? (
              <CheckCircle2 className="size-4 shrink-0 text-success" />
            ) : (
              <AlertTriangle className="size-4 shrink-0 text-destructive" />
            )}
            <div className="min-w-0 flex-1">
              <div className="flex items-center justify-between gap-2 text-xs">
                <span className="truncate font-medium text-foreground">{title}</span>
                <span className="shrink-0 font-mono text-muted-foreground tabular-nums">
                  {isDone
                    ? `本次已写 ${workflow.generatedInRun ?? 0} 章`
                    : saving
                      ? `${stages.length} / ${stages.length} 步已完成`
                      : `步骤 ${currentIndex + 1} / ${stages.length}${total > 0 ? ` · ${done}/${total}` : ""}`}
                </span>
              </div>
              {isRunning && (
                <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-secondary">
                  <div
                    className="h-full rounded-full bg-primary transition-all duration-300"
                    style={{ width: `${pct}%` }}
                  />
                </div>
              )}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {isRunning && onPauseWorkflow && (
              <Button variant="outline" size="sm" disabled={busy} onClick={onPauseWorkflow}>
                <Pause className="size-3.5" />
                暂停并保留进度
              </Button>
            )}
            {(isPaused || isFailed) && onResumeWorkflow && (
              <Button size="sm" disabled={busy} onClick={onResumeWorkflow}>
                <Play className="size-3.5" />
                断点续跑
              </Button>
            )}
            {isDone && workflow.stopReason === "safety_cap" && onContinueAfterCap && (
              <Button size="sm" disabled={busy} onClick={onContinueAfterCap}>
                <Play className="size-3.5" />
                继续续写
              </Button>
            )}
            {isDone && workflow.stopReason === "concluded" && onFullArcReview && (
              <Button size="sm" variant="outline" disabled={busy} onClick={onFullArcReview}>
                <Sparkles className="size-3.5" />
                发起全篇通查
              </Button>
            )}
            {!isRunning && onDismiss && (
              <Button variant="ghost" size="icon-sm" aria-label="关闭提示" onClick={onDismiss}>
                <X className="size-3.5" />
              </Button>
            )}
          </div>
        </div>
      </div>
    );
  }

  if (showSingleRun && activeRun) {
    const isRunning = activeRun.status === "pending" || activeRun.status === "running";
    const total = Math.max(0, activeRun.progress.unitsTotal);
    const done = Math.max(0, Math.min(total, activeRun.progress.unitsDone));
    const pct = total > 0 ? Math.min(99, Math.max(10, Math.floor((done / total) * 100))) : 35;
    const taskName = taskLabels[activeRun.taskType] ?? activeRun.taskType;
    const label = activeRun.progress.currentLabel ? `：${activeRun.progress.currentLabel}` : "";

    return (
      <div
        role="status"
        aria-live="polite"
        className="rounded-xl border bg-card px-4 py-3 shadow-xs"
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 flex-1 items-center gap-3">
            {isRunning ? (
              <span className="size-2.5 shrink-0 animate-pulse rounded-full bg-primary" />
            ) : (
              <AlertTriangle className="size-4 shrink-0 text-destructive" />
            )}
            <div className="min-w-0 flex-1">
              <div className="flex items-center justify-between gap-2 text-xs">
                <span className="truncate font-medium text-foreground">
                  {isRunning
                    ? `${taskName}进行中${label}`
                    : `${taskName}未完成：${activeRun.error ?? "可尝试恢复继续"}`}
                </span>
                {total > 0 && (
                  <span className="shrink-0 font-mono text-muted-foreground tabular-nums">
                    {done} / {total}
                  </span>
                )}
              </div>
              {isRunning && (
                <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-secondary">
                  <div
                    className="h-full rounded-full bg-primary transition-all duration-300"
                    style={{ width: `${pct}%` }}
                  />
                </div>
              )}
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {isRunning && onCancelRun && (
              <Button variant="outline" size="sm" disabled={busy} onClick={onCancelRun}>
                <Pause className="size-3.5" />
                取消任务
              </Button>
            )}
            {!isRunning && onResumeRun && (
              <Button size="sm" disabled={busy} onClick={onResumeRun}>
                <Play className="size-3.5" />
                继续未完成部分
              </Button>
            )}
          </div>
        </div>
      </div>
    );
  }

  return null;
}
