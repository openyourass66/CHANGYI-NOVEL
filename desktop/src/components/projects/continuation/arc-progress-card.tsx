"use client";

import { CheckCircle2, CircleDashed, Compass, SlidersHorizontal } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import type { ArcProgressView } from "@/lib/continuation-view";

const PENDING_KIND_LABEL: Record<string, string> = {
  mainline: "主线",
  must_write: "必写情节",
  closing_goal: "收束目标",
  foreshadowing: "伏笔回收",
  continuity: "通查缺口",
  gap: "补写缺口",
};

function formatChapterNumbers(nums: number[]): string {
  if (!nums.length) return "";
  const sorted = [...new Set(nums)].sort((a, b) => a - b);
  if (sorted.length === 1) return `第 ${sorted[0]} 章`;
  const contiguous = sorted.every((n, i) => i === 0 || n === sorted[i - 1] + 1);
  if (contiguous) return `第 ${sorted[0]}–${sorted[sorted.length - 1]} 章`;
  return `第 ${sorted.join("、")} 章`;
}

export function ArcProgressCard({
  progress,
  planDone = false,
  compact = false,
  onOpenSettings,
}: {
  progress: ArcProgressView | null | undefined;
  planDone?: boolean;
  compact?: boolean;
  onOpenSettings?: () => void;
}) {
  if (!progress) {
    return (
      <div className="rounded-xl border border-dashed bg-muted/20 p-4 text-xs text-muted-foreground">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 font-medium text-foreground">
            <Compass className="size-4 text-muted-foreground" />
            <span>篇章进度（由 AI 每轮维护）</span>
          </div>
          {onOpenSettings && (
            <Button variant="ghost" size="sm" className="h-7 px-2 text-xs" onClick={onOpenSettings}>
              <SlidersHorizontal className="size-3.5" />
              调整创作配置
            </Button>
          )}
        </div>
        <p className="mt-1.5 leading-relaxed">
          首次启动自动续写后，AI 会根据你的创作方向拟定粗略走向，并在每轮成稿通过核查后更新已完成节点、对应章号与待完成目标。
        </p>
      </div>
    );
  }

  const completed = progress.completedNodes ?? [];
  const pending = progress.pendingGoals ?? [];

  return (
    <section
      aria-label="篇章进度"
      className="space-y-3 rounded-xl border bg-card p-4"
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <Compass className="size-4 text-primary" />
          <h3 className="text-sm font-semibold">篇章进度</h3>
          {progress.lastRound ? (
            <Badge variant="secondary" className="font-mono text-[11px]">
              第 {progress.lastRound} 轮更新
            </Badge>
          ) : null}
          {planDone && (
            <Badge variant="outline" className="border-emerald-500/40 bg-emerald-500/10 text-emerald-700 dark:text-emerald-400">
              通查通过 · 已完结
            </Badge>
          )}
        </div>
        {onOpenSettings && (
          <Button variant="outline" size="sm" className="h-7 px-2.5 text-xs" onClick={onOpenSettings}>
            <SlidersHorizontal className="size-3.5" />
            修改创作配置
          </Button>
        )}
      </div>

      {progress.roughTrajectory && (
        <div className="rounded-lg border bg-muted/25 px-3 py-2.5 text-xs leading-relaxed text-foreground">
          <span className="mr-1.5 font-medium text-muted-foreground">粗略走向：</span>
          {progress.roughTrajectory}
        </div>
      )}

      <div className={compact ? "space-y-3" : "grid gap-3 md:grid-cols-2"}>
        {/* Completed Nodes */}
        <div className="space-y-2 rounded-lg border bg-background p-3">
          <div className="flex items-center justify-between text-xs font-medium">
            <span className="flex items-center gap-1.5 text-emerald-700 dark:text-emerald-400">
              <CheckCircle2 className="size-3.5" />
              已完成节点
            </span>
            <span className="font-mono text-muted-foreground">{completed.length}</span>
          </div>
          {completed.length === 0 ? (
            <p className="text-xs text-muted-foreground">尚无已完成的成稿节点</p>
          ) : (
            <ul className="space-y-2">
              {completed.map((node, idx) => (
                <li key={`${node.title}-${idx}`} className="space-y-0.5 text-xs">
                  <div className="flex flex-wrap items-center justify-between gap-1.5">
                    <span className="font-medium text-foreground">{node.title}</span>
                    {node.chapterNumbers.length > 0 && (
                      <span className="rounded bg-emerald-500/10 px-1.5 py-0.5 font-mono text-[11px] text-emerald-700 dark:text-emerald-400">
                        {formatChapterNumbers(node.chapterNumbers)}
                      </span>
                    )}
                  </div>
                  {node.summary && (
                    <p className="text-[11px] leading-relaxed text-muted-foreground">{node.summary}</p>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>

        {/* Pending Goals */}
        <div className="space-y-2 rounded-lg border bg-background p-3">
          <div className="flex items-center justify-between text-xs font-medium">
            <span className="flex items-center gap-1.5 text-amber-700 dark:text-amber-400">
              <CircleDashed className="size-3.5" />
              待完成目标
            </span>
            <span className="font-mono text-muted-foreground">{pending.length}</span>
          </div>
          {pending.length === 0 ? (
            <p className="text-xs text-muted-foreground">
              {planDone ? "所有目标已完成并通过全篇通查。" : "当前无剩余待完成目标。"}
            </p>
          ) : (
            <ul className="space-y-2">
              {pending.map((goal, idx) => (
                <li key={`${goal.title}-${idx}`} className="space-y-0.5 text-xs">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="font-medium text-foreground">{goal.title}</span>
                    {goal.kind && (
                      <Badge variant="outline" className="h-4 px-1.5 text-[10px]">
                        {PENDING_KIND_LABEL[goal.kind] ?? goal.kind}
                      </Badge>
                    )}
                  </div>
                  {goal.note && (
                    <p className="text-[11px] leading-relaxed text-muted-foreground">{goal.note}</p>
                  )}
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </section>
  );
}
