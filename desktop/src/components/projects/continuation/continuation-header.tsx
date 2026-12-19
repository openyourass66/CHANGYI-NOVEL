"use client";

import { Link } from "react-router-dom";
import {
  BookOpen,
  History,
  Loader2,
  Play,
  Plus,
  Save,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ProjectFork, type ForkOrigin } from "@/components/projects/project-fork";
import type { ChapterSummary } from "@/lib/chapters-view";
import type { ProfileView } from "@/lib/ai/profiles";
import type { ContinuationPlanView, LengthMode } from "@/lib/continuation-view";
import { cn } from "@/lib/utils";

export type WorkbenchSubTab = "drafts" | "outline" | "review";

export function ContinuationHeader({
  projectId,
  projectName,
  origin,
  chapters,
  lastNumber,
  plans,
  selectedPlan,
  historyCount,
  showHistory,
  onToggleHistory,
  onSelectPlan,
  onNewDirection,
  onGenerateDirections,
  profiles,
  profileId,
  onProfileChange,
  lengthMode,
  onLengthModeChange,
  targetChapters,
  onTargetChaptersChange,
  maxChaptersPerRun,
  subTab,
  onSubTabChange,
  draftCount,
  outlineCount,
  openIssueCount,
  savingWork,
  savedWorkId,
  onSaveWork,
  onOpenSettings,
  onStartAutoContinue,
  disabled,
}: {
  projectId: string;
  projectName: string;
  origin?: ForkOrigin;
  chapters: ChapterSummary[];
  lastNumber: number;
  plans: ContinuationPlanView[];
  selectedPlan: ContinuationPlanView | null;
  historyCount: number;
  showHistory: boolean;
  onToggleHistory: () => void;
  onSelectPlan: (planId: string) => void;
  onNewDirection: () => void;
  onGenerateDirections: () => void;
  profiles: ProfileView[];
  profileId: string;
  onProfileChange: (id: string) => void;
  lengthMode: LengthMode;
  onLengthModeChange: (mode: LengthMode) => void;
  targetChapters: number;
  onTargetChaptersChange: (n: number) => void;
  maxChaptersPerRun: number;
  subTab: WorkbenchSubTab;
  onSubTabChange: (tab: WorkbenchSubTab) => void;
  draftCount: number;
  outlineCount: number;
  openIssueCount: number;
  savingWork: boolean;
  savedWorkId: string | null;
  onSaveWork: () => void;
  onOpenSettings: () => void;
  onStartAutoContinue: () => void;
  disabled: boolean;
}) {
  const activePlans = plans.filter((p) => !p.isBranch);
  const startLabel = origin
    ? `分支起点：${origin.sourceProjectName} 第 ${origin.ordinal} 章 → 从第 ${lastNumber + 1} 章续写`
    : lastNumber > 0
      ? `从第 ${lastNumber + 1} 章续写`
      : "从第 1 章开始创作";

  return (
    <div className="space-y-3 rounded-xl border bg-card p-3.5 sm:p-4">
      {/* Row 1: Title + Start Badge + Primary Actions */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <h1 className="truncate text-base font-semibold tracking-tight sm:text-lg">
            {projectName}
          </h1>
          <Badge variant="secondary" className="text-xs font-normal">
            {startLabel}
          </Badge>
          {origin?.sourceExists && (
            <Link
              to={`/projects/${origin.sourceProjectId}/continuation`}
              className="text-xs text-primary underline-offset-2 hover:underline"
            >
              查看原项目
            </Link>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {!origin && chapters.length >= 2 && (
            <ProjectFork
              projectId={projectId}
              chapters={chapters}
              origin={origin}
              disabled={disabled}
            />
          )}
          <Button
            variant="outline"
            size="sm"
            onClick={onOpenSettings}
            aria-label="打开创作设置"
          >
            <SlidersHorizontal className="size-3.5" />
            <span>创作设置</span>
            <span className="hidden text-xs text-muted-foreground sm:inline">
              红线 · 蓝图 · 护栏
            </span>
          </Button>
          {savedWorkId ? (
            <Button asChild variant="outline" size="sm">
              <Link to={`/works/${savedWorkId}`}>
                <BookOpen className="size-3.5" />
                去作品库阅读
              </Link>
            </Button>
          ) : (
            <Button
              variant="outline"
              size="sm"
              disabled={!selectedPlan || draftCount === 0 || savingWork}
              onClick={onSaveWork}
            >
              {savingWork ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <Save className="size-3.5" />
              )}
              保存到作品库
            </Button>
          )}
          <Button
            size="sm"
            disabled={disabled || !selectedPlan || !profileId}
            onClick={onStartAutoContinue}
          >
            <Play className="size-3.5" />
            {draftCount > 0 ? "继续续写" : "开始自动续写"}
          </Button>
        </div>
      </div>

      {/* Row 2: Direction Switcher + Model + Length Mode + Content Sub-Tabs */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-t pt-2.5">
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="text-muted-foreground">方向</span>
          {activePlans.length > 0 ? (
            <Select
              value={selectedPlan?.id ?? ""}
              onValueChange={onSelectPlan}
              disabled={disabled}
            >
              <SelectTrigger className="h-8 max-w-56 text-xs font-medium" aria-label="选择当前方向">
                <SelectValue placeholder="选择续写方向" />
              </SelectTrigger>
              <SelectContent>
                {activePlans.map((plan) => (
                  <SelectItem key={plan.id} value={plan.id}>
                    {plan.direction}
                    {plan.status === "active" ? "（当前）" : ""}
                  </SelectItem>
                ))}
                {selectedPlan?.isBranch && (
                  <SelectItem value={selectedPlan.id}>
                    [历史分支] {selectedPlan.direction}
                  </SelectItem>
                )}
              </SelectContent>
            </Select>
          ) : (
            <span className="text-muted-foreground">尚无方向</span>
          )}

          <Button
            variant="outline"
            size="sm"
            className="h-8 px-2.5 text-xs"
            disabled={disabled}
            onClick={onNewDirection}
          >
            <Plus className="size-3.5" />
            新方向
          </Button>

          <Button
            variant="ghost"
            size="sm"
            className="h-8 px-2.5 text-xs"
            disabled={disabled || !profileId}
            onClick={onGenerateDirections}
          >
            <Sparkles className="size-3.5" />
            AI 推荐方向
          </Button>

          {historyCount > 0 && (
            <Button
              variant={showHistory ? "secondary" : "ghost"}
              size="sm"
              className="h-8 px-2.5 text-xs"
              onClick={onToggleHistory}
            >
              <History className="size-3.5" />
              历史分支（{historyCount}）
            </Button>
          )}

          <span className="hidden text-border md:inline">|</span>

          <Select
            value={profileId}
            onValueChange={onProfileChange}
            disabled={disabled || profiles.length === 0}
          >
            <SelectTrigger className="h-8 max-w-44 text-xs" aria-label="选择模型档案">
              <SelectValue placeholder="请先配置模型" />
            </SelectTrigger>
            <SelectContent>
              {profiles.map((p) => (
                <SelectItem key={p.id} value={p.id}>
                  {p.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>

          <Select
            value={lengthMode}
            onValueChange={(v) => onLengthModeChange(v as LengthMode)}
            disabled={disabled}
          >
            <SelectTrigger className="h-8 max-w-52 text-xs font-medium" aria-label="选择篇幅模式">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="auto_arc">
                按蓝图自然完结（上限 {maxChaptersPerRun} 章）
              </SelectItem>
              <SelectItem value="fixed">指定章数…</SelectItem>
            </SelectContent>
          </Select>

          {lengthMode === "fixed" && (
            <div className="inline-flex items-center gap-1">
              <Input
                type="number"
                min={1}
                max={100}
                value={targetChapters}
                disabled={disabled}
                aria-label="指定续写章数"
                onChange={(e) => {
                  const n = Number(e.target.value);
                  if (Number.isFinite(n)) onTargetChaptersChange(Math.max(1, Math.min(100, n)));
                }}
                className="h-8 w-16 px-2 text-xs font-mono"
              />
              <span className="text-muted-foreground">章</span>
            </div>
          )}
        </div>

        {/* Content-centric Sub-Tabs with Real Artifact Counts */}
        <div className="flex items-center gap-4 text-xs sm:text-sm" role="tablist" aria-label="续写工作区视角">
          <button
            type="button"
            role="tab"
            aria-selected={subTab === "drafts"}
            onClick={() => onSubTabChange("drafts")}
            className={cn(
              "border-b-2 pb-1 transition-colors",
              subTab === "drafts"
                ? "border-primary font-semibold text-foreground"
                : "border-transparent text-muted-foreground hover:text-foreground",
            )}
          >
            正文草稿{" "}
            <span className="font-mono text-xs opacity-75">
              {outlineCount > 0 ? `${draftCount}/${outlineCount}` : `${draftCount}`}
            </span>
          </button>

          <button
            type="button"
            role="tab"
            aria-selected={subTab === "outline"}
            onClick={() => onSubTabChange("outline")}
            className={cn(
              "border-b-2 pb-1 transition-colors",
              subTab === "outline"
                ? "border-primary font-semibold text-foreground"
                : "border-transparent text-muted-foreground hover:text-foreground",
            )}
          >
            章纲规划{" "}
            <span className="font-mono text-xs opacity-75">{outlineCount}章</span>
          </button>

          <button
            type="button"
            role="tab"
            aria-selected={subTab === "review"}
            onClick={() => onSubTabChange("review")}
            className={cn(
              "flex items-center gap-1.5 border-b-2 pb-1 transition-colors",
              subTab === "review"
                ? "border-primary font-semibold text-foreground"
                : "border-transparent text-muted-foreground hover:text-foreground",
            )}
          >
            审查与记忆
            {openIssueCount > 0 && (
              <span className="rounded-full bg-destructive/15 px-1.5 py-0.5 font-mono text-[11px] leading-none text-destructive">
                {openIssueCount}
              </span>
            )}
          </button>
        </div>
      </div>
    </div>
  );
}
