"use client";

import { Link } from "react-router-dom";
import {
  BookOpen,
  History,
  Loader2,
  MoreHorizontal,
  Play,
  Plus,
  Save,
  SlidersHorizontal,
  Sparkles,
} from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ProjectFork, type ForkOrigin } from "@/components/projects/project-fork";
import type { ChapterSummary } from "@/lib/chapters-view";
import type { ContinuationPlanView } from "@/lib/continuation-view";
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
  hasProfile,
  subTab,
  onSubTabChange,
  draftCount,
  outlineCount,
  errorIssueCount,
  totalOpenIssueCount,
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
  hasProfile: boolean;
  subTab: WorkbenchSubTab;
  onSubTabChange: (tab: WorkbenchSubTab) => void;
  draftCount: number;
  outlineCount: number;
  errorIssueCount: number;
  totalOpenIssueCount: number;
  savingWork: boolean;
  savedWorkId: string | null;
  onSaveWork: () => void;
  onOpenSettings: () => void;
  onStartAutoContinue: () => void;
  disabled: boolean;
}) {
  const activePlans = plans.filter((p) => !p.isBranch);
  const subtitle = origin
    ? `分支自《${origin.sourceProjectName}》第 ${origin.ordinal} 章 · 续写第 ${lastNumber + 1} 章起`
    : lastNumber > 0
      ? `从第 ${lastNumber + 1} 章续写`
      : "从第 1 章开始创作";

  return (
    <div className="space-y-3 border-b pb-3">
      {/* Row 1: Clean Title + Direction + Only 3 Primary Controls */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 flex-wrap items-center gap-2.5">
          <div className="min-w-0">
            <div className="flex items-center gap-2">
              <h1 className="truncate text-lg font-semibold tracking-tight">
                {projectName}
              </h1>
              {activePlans.length > 0 && (
                <Select
                  value={selectedPlan?.id ?? ""}
                  onValueChange={onSelectPlan}
                  disabled={disabled}
                >
                  <SelectTrigger
                    className="h-8 max-w-52 text-xs font-medium"
                    aria-label="选择当前方向"
                  >
                    <SelectValue placeholder="选择方向" />
                  </SelectTrigger>
                  <SelectContent>
                    {activePlans.map((plan) => (
                      <SelectItem key={plan.id} value={plan.id}>
                        {plan.direction}
                      </SelectItem>
                    ))}
                    {selectedPlan?.isBranch && (
                      <SelectItem value={selectedPlan.id}>
                        [历史分支] {selectedPlan.direction}
                      </SelectItem>
                    )}
                  </SelectContent>
                </Select>
              )}
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label="更多方向操作"
                    disabled={disabled}
                  >
                    <MoreHorizontal className="size-4" />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent align="start">
                  <DropdownMenuItem onSelect={onNewDirection}>
                    <Plus className="size-4" />
                    新建自定义方向
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    disabled={!hasProfile}
                    onSelect={onGenerateDirections}
                  >
                    <Sparkles className="size-4" />
                    AI 推荐候选方向
                  </DropdownMenuItem>
                  {historyCount > 0 && (
                    <>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem onSelect={onToggleHistory}>
                        <History className="size-4" />
                        {showHistory ? "收起历史分支" : `查看历史分支（${historyCount}）`}
                      </DropdownMenuItem>
                    </>
                  )}
                  {origin?.sourceExists && (
                    <>
                      <DropdownMenuSeparator />
                      <DropdownMenuItem asChild>
                        <Link to={`/projects/${origin.sourceProjectId}/continuation`}>
                          查看原项目
                        </Link>
                      </DropdownMenuItem>
                    </>
                  )}
                </DropdownMenuContent>
              </DropdownMenu>
            </div>
            <p className="text-xs text-muted-foreground">{subtitle}</p>
          </div>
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
            创作设置
          </Button>
          {savedWorkId ? (
            <Button asChild variant="outline" size="sm">
              <Link to={`/works/${savedWorkId}`}>
                <BookOpen className="size-3.5" />
                打开作品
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
            disabled={disabled || !selectedPlan || !hasProfile}
            onClick={onStartAutoContinue}
          >
            <Play className="size-3.5" />
            {draftCount > 0 ? "继续续写" : "开始自动续写"}
          </Button>
        </div>
      </div>

      {/* Row 2: Clean 3-Tab View Switcher */}
      <div
        className="flex items-center gap-6 text-sm"
        role="tablist"
        aria-label="续写工作区视角"
      >
        <button
          type="button"
          role="tab"
          aria-selected={subTab === "drafts"}
          onClick={() => onSubTabChange("drafts")}
          className={cn(
            "border-b-2 pb-1.5 transition-colors",
            subTab === "drafts"
              ? "border-primary font-semibold text-foreground"
              : "border-transparent text-muted-foreground hover:text-foreground",
          )}
        >
          正文草稿{" "}
          <span className="font-mono text-xs opacity-70">
            {outlineCount > 0 ? `${draftCount}/${outlineCount}` : `${draftCount}`}
          </span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={subTab === "outline"}
          onClick={() => onSubTabChange("outline")}
          className={cn(
            "border-b-2 pb-1.5 transition-colors",
            subTab === "outline"
              ? "border-primary font-semibold text-foreground"
              : "border-transparent text-muted-foreground hover:text-foreground",
          )}
        >
          章纲规划 <span className="font-mono text-xs opacity-70">{outlineCount}章</span>
        </button>

        <button
          type="button"
          role="tab"
          aria-selected={subTab === "review"}
          onClick={() => onSubTabChange("review")}
          className={cn(
            "flex items-center gap-1.5 border-b-2 pb-1.5 transition-colors",
            subTab === "review"
              ? "border-primary font-semibold text-foreground"
              : "border-transparent text-muted-foreground hover:text-foreground",
          )}
        >
          审查与记忆
          {errorIssueCount > 0 ? (
            <span
              className="rounded-full bg-destructive/15 px-1.5 py-0.5 font-mono text-[11px] leading-none text-destructive"
              title={`${errorIssueCount} 处严重矛盾`}
            >
              {errorIssueCount}
            </span>
          ) : totalOpenIssueCount > 0 ? (
            <span
              className="font-mono text-xs text-muted-foreground"
              title={`${totalOpenIssueCount} 条轻微提示`}
            >
              ({totalOpenIssueCount})
            </span>
          ) : null}
        </button>
      </div>
    </div>
  );
}
