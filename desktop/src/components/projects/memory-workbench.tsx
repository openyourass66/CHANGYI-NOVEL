"use client";

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import Link from "@/compat/link";
import { notify } from "@/components/operation-prompt";
import { ArrowRight, Check, ChevronDown, Download, Feather, Loader2, MapPin, MoreHorizontal, Pencil, Plus, RotateCcw, Search, ShieldAlert, Sparkles, Trash2, TriangleAlert, X } from "lucide-react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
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
import {
  MEMORY_CATEGORY,
  MEMORY_STATUS,
  MEMORY_STATUS_TONE,
  toneClass,
  type MemoryCategory,
} from "@/lib/domain";
import { cn } from "@/lib/utils";
import {
  formatMemoryScopeLabel,
  type KeyConflict,
  type KnowledgeView,
  type MemoryEntryView,
  type MemoryLayer,
} from "@/lib/memory-view";
import type { ProposalView } from "@/lib/ai/types";
import { MemoryEditor, type ChapterOption } from "@/components/projects/memory-editor";
import { MemoryImportDialog } from "@/components/projects/memory-import-dialog";
import { KnowledgePanel } from "@/components/projects/knowledge-panel";
import { ProjectNav } from "@/components/projects/project-nav";
import { AnalysisPanel } from "@/components/projects/analysis-panel";
import { CloudAuthorizeDialog } from "@/components/projects/cloud-authorize-dialog";
import { useAnalysisRun } from "@/components/projects/use-analysis-run";
import type { ProfileView } from "@/lib/ai/profiles";
import type { RunStatusView } from "@/lib/ai/runner";
import type { TaskSummary } from "@/lib/ai/tasks/registry";

type MemoryListResponse = {
  entries: MemoryEntryView[];
  counts: Record<string, number>;
  conflicts: KeyConflict[];
  error?: string;
};

const ALL = "all" as const;
const CORE = "core" as const;
const RULES = "rules" as const;
type CategoryFilter = MemoryCategory | typeof CORE | typeof RULES | typeof ALL;

const dateFmt = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});

const CORE_CATEGORIES: MemoryCategory[] = [
  "character",
  "story-bible",
  "timeline",
  "thread",
  "style",
  "glossary",
];
const FIVE_CORE_GROUPS: { id: CategoryFilter; label: string; categories: MemoryCategory[] }[] = [
  { id: "character", label: "人物档案", categories: ["character"] },
  { id: RULES, label: "世界与规则（含术语）", categories: ["story-bible", "glossary"] },
  { id: "timeline", label: "时间线（关键节点）", categories: ["timeline"] },
  { id: "thread", label: "未解悬念", categories: ["thread"] },
  { id: "style", label: "文风指南", categories: ["style"] },
];
const INDEX_CATEGORIES: MemoryCategory[] = ["chapter-note", "summary", "outline"];
const CORE_SET = new Set<MemoryCategory>(CORE_CATEGORIES);

export type AnalysisChapterItem = {
  id: string;
  index: number;
  normalizedIndex: number;
  volumeTitle?: string | null;
  title: string;
  rawTitle: string;
  charCount: number;
};

export function MemoryWorkbench({
  projectId,
  projectName,
  initialEntries,
  initialCounts,
  initialConflicts,
  initialKnowledge,
  initialProposals = [],
  chapters,
  analysisChapters = [],
  profiles = [],
  analysisProfileId = null,
  analysisTasks = [],
  initialAnalysisRun = null,
  analysisTaskRuns = {},
  defaultOpenExtract = false,
  plans = [],
  focusEntryId = null,
}: {
  projectId: string;
  projectName: string;
  initialEntries: MemoryEntryView[];
  initialCounts: Record<string, number>;
  initialConflicts: KeyConflict[];
  initialKnowledge: KnowledgeView[];
  initialProposals?: ProposalView[];
  chapters: ChapterOption[];
  analysisChapters?: AnalysisChapterItem[];
  profiles?: ProfileView[];
  analysisProfileId?: string | null;
  analysisTasks?: TaskSummary[];
  initialAnalysisRun?: RunStatusView | null;
  analysisTaskRuns?: Record<string, RunStatusView | null>;
  defaultOpenExtract?: boolean;
  plans?: { id: string; direction: string }[];
  /** 由 ?entry= 传入时，进入页面后滚动到该条目并短暂高亮。 */
  focusEntryId?: string | null;
}) {
  const [entries, setEntries] = useState(initialEntries);
  const [counts, setCounts] = useState(initialCounts);
  const [conflicts, setConflicts] = useState(initialConflicts);
  const [proposals, setProposals] = useState<ProposalView[]>(initialProposals);
  const [category, setCategory] = useState<CategoryFilter>(() => {
    if (focusEntryId) {
      const target = initialEntries.find((e) => e.id === focusEntryId);
      if (target && !CORE_SET.has(target.category)) return target.category;
    }
    const coreCount = CORE_CATEGORIES.reduce((sum, c) => sum + (initialCounts[c] ?? 0), 0);
    const totalCount = Object.values(initialCounts).reduce((a, b) => a + b, 0);
    return coreCount > 0 || totalCount === 0 ? CORE : ALL;
  });
  const [layer, setLayer] = useState<MemoryLayer | typeof ALL>(ALL);
  const [planFilter, setPlanFilter] = useState<string>(ALL);
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<"entries" | "inbox" | "knowledge" | "conflicts">("entries");
  const [loading, setLoading] = useState(false);
  const [proposalBusy, setProposalBusy] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [deleting, setDeleting] = useState(false);
  const [confirmBulkDelete, setConfirmBulkDelete] = useState(false);
  const [flashEntryId, setFlashEntryId] = useState<string | null>(focusEntryId);
  const [editor, setEditor] = useState<{
    entry: MemoryEntryView | null;
    category: MemoryCategory;
  } | null>(null);
  const [extractDrawerOpen, setExtractDrawerOpen] = useState(defaultOpenExtract);

  const defaultProfileId = useMemo(
    () =>
      analysisProfileId ??
      profiles.find((p) => p.isDefault)?.id ??
      profiles[0]?.id ??
      "",
    [analysisProfileId, profiles],
  );

  const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const entriesScrollRef = useRef<HTMLDivElement | null>(null);
  const entriesPanelRef = useRef<HTMLDivElement | null>(null);

  useLayoutEffect(() => {
    if (tab !== "entries") return;
    const panel = entriesPanelRef.current;
    const root = rootRef.current;
    if (!panel || !root) return;
    const fitToWindow = () => {
      const top = panel.getBoundingClientRect().top + window.scrollY;
      const height = window.innerWidth >= 768 ? `${Math.max(200, Math.floor(window.innerHeight - top - 24))}px` : "";
      if (panel.style.height !== height) panel.style.height = height;
    };
    fitToWindow();
    const observer = new ResizeObserver(fitToWindow);
    observer.observe(root);
    if (root.parentElement) observer.observe(root.parentElement);
    const header = root.querySelector("header");
    if (header) observer.observe(header);
    if (panel.parentElement) observer.observe(panel.parentElement);
    window.addEventListener("resize", fitToWindow);
    return () => { observer.disconnect(); window.removeEventListener("resize", fitToWindow); };
  }, [tab]);

  useEffect(() => {
    entriesScrollRef.current?.scrollTo({ top: 0, behavior: "instant" });
  }, [category, query]);

  // 由连续性检查的问题「相关记忆」跳转进来时，把目标条目滚到视野中央并高亮一下。
  useEffect(() => {
    if (!focusEntryId) return;
    const el = rootRef.current?.querySelector<HTMLElement>(`[data-entry-id="${focusEntryId}"]`);
    const region = entriesScrollRef.current;
    if (el && region) region.scrollTop += el.getBoundingClientRect().top - region.getBoundingClientRect().top - (region.clientHeight - el.clientHeight) / 2;
    const timer = window.setTimeout(() => setFlashEntryId(null), 2000);
    return () => window.clearTimeout(timer);
  }, [focusEntryId]);

  const load = useCallback(
    async (
      nextCategory: CategoryFilter,
      nextQuery: string,
      nextLayer: MemoryLayer | typeof ALL = layer,
      nextPlan: string = planFilter,
    ) => {
      setLoading(true);
      try {
        const p = new URLSearchParams();
        if (nextCategory !== ALL && nextCategory !== CORE && nextCategory !== RULES) {
          p.set("category", nextCategory);
        }
        if (nextQuery.trim()) p.set("q", nextQuery.trim());
        if (nextLayer !== ALL) p.set("layer", nextLayer);
        if (nextLayer === "creation" && nextPlan !== ALL) p.set("planId", nextPlan);
        const res = await fetch(`/api/projects/${projectId}/memory?${p.toString()}`, {
          cache: "no-store",
        });
        const data = (await res.json()) as MemoryListResponse;
        if (!res.ok) throw new Error(data.error ?? "加载失败");
        setEntries(data.entries);
        setCounts(data.counts);
        setConflicts(data.conflicts);
        setSelectedIds((prev) => {
          if (prev.size === 0) return prev;
          const valid = new Set(data.entries.map((e) => e.id));
          const next = new Set([...prev].filter((id) => valid.has(id)));
          return next.size === prev.size ? prev : next;
        });
      } catch (err) {
        notify.error(err instanceof Error ? err.message : "加载失败");
      } finally {
        setLoading(false);
      }
    },
    [projectId, layer, planFilter],
  );

  function selectCategory(next: CategoryFilter) {
    setCategory(next);
    void load(next, query, layer, planFilter);
  }

  function selectLayer(next: MemoryLayer | typeof ALL) {
    setLayer(next);
    const nextPlan = next === "creation" ? planFilter : ALL;
    if (next !== "creation") setPlanFilter(ALL);
    void load(category, query, next, nextPlan);
  }

  function selectPlanFilter(next: string) {
    setPlanFilter(next);
    void load(category, query, layer, next);
  }

  function onQueryChange(value: string) {
    setQuery(value);
    if (debounceRef.current) clearTimeout(debounceRef.current);
    debounceRef.current = setTimeout(() => void load(category, value, layer, planFilter), 300);
  }

  const refreshProposals = useCallback(async () => {
    try {
      const res = await fetch(`/api/projects/${projectId}/proposals`, { cache: "no-store" });
      const data = (await res.json()) as { proposals?: ProposalView[] };
      if (res.ok && data.proposals) setProposals(data.proposals);
    } catch {
      // 刷新失败不打断主流程
    }
  }, [projectId]);

  async function resolveProposal(id: string, action: "accept" | "reject" | "force-accept") {
    setProposalBusy(id);
    try {
      const url =
        action === "force-accept"
          ? `/api/proposals/${id}/accept?force=1`
          : `/api/proposals/${id}/${action}`;
      const res = await fetch(url, { method: "POST" });
      const data = (await res.json()) as { message?: string; error?: string };
      if (!res.ok) throw new Error(data.error ?? "操作失败");
      if (data.message) notify.warning(data.message);
      else notify.success(action === "reject" ? "已忽略提案，保留现有记忆" : "已采纳并写入记忆");
      await Promise.all([refreshProposals(), load(category, query, layer, planFilter)]);
    } catch (err) {
      notify.error(err instanceof Error ? err.message : "操作失败");
    } finally {
      setProposalBusy(null);
    }
  }

  async function acceptAllPending() {
    setProposalBusy("accept-all");
    try {
      const res = await fetch(`/api/projects/${projectId}/proposals/accept-all`, { method: "POST" });
      const data = (await res.json()) as { accepted?: number; conflicted?: number; error?: string };
      if (!res.ok) throw new Error(data.error ?? "批量采纳失败");
      notify.success(
        `已采纳 ${data.accepted ?? 0} 条${data.conflicted ? `，${data.conflicted} 条冲突待裁决` : ""}`,
      );
      await Promise.all([refreshProposals(), load(category, query, layer, planFilter)]);
    } catch (err) {
      notify.error(err instanceof Error ? err.message : "批量采纳失败");
    } finally {
      setProposalBusy(null);
    }
  }

  function openCreate() {
    setEditor({
      entry: null,
      category:
        category === ALL || category === CORE
          ? CORE_CATEGORIES[0]
          : category === RULES
            ? "story-bible"
            : category,
    });
  }

  function openEdit(entry: MemoryEntryView) {
    setEditor({ entry, category: entry.category });
  }

  function afterMutate() {
    setEditor(null);
    void load(category, query);
  }

  function toggleSelected(id: string) {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  async function bulkDelete() {
    if (selectedIds.size === 0) return;
    setDeleting(true);
    try {
      const res = await fetch(`/api/projects/${projectId}/memory/bulk-delete`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ids: [...selectedIds] }),
      });
      const data = (await res.json()) as { deleted?: number; entries?: number; error?: string };
      if (!res.ok) throw new Error(data.error ?? "删除失败");
      notify.success(`已删除 ${data.entries ?? selectedIds.size} 条记忆（含历史版本共 ${data.deleted ?? 0} 条）`);
      setSelectedIds(new Set());
      setConfirmBulkDelete(false);
      await load(category, query);
    } catch (err) {
      notify.error(err instanceof Error ? err.message : "删除失败");
    } finally {
      setDeleting(false);
    }
  }

  const {
    run: styleRun,
    runActive: styleRunning,
    busy: styleBusy,
    preview: stylePreview,
    authOpen: styleAuthOpen,
    setAuthOpen: setStyleAuthOpen,
    authorizing: styleAuthorizing,
    start: startStyleSample,
    confirmAuthorize: confirmStyleAuthorize,
  } = useAnalysisRun({
    projectId,
    initialRun: null,
    onSettled: (settled) => {
      if (settled.status === "done") {
        notify.success("已抽样生成《文风指南》，并写入故事记忆/提案");
      }
      void Promise.all([refreshProposals(), load(category, query, layer, planFilter)]);
    },
  });

  async function handleSampleStyle() {
    if (!defaultProfileId) {
      notify.error("请先在「设置」中配置模型档案。");
      return;
    }
    if (chapters.length === 0) {
      notify.error("请先导入原著章节，再抽样生成文风指南。");
      return;
    }
    await startStyleSample({
      taskType: "style-sample",
      profileId: defaultProfileId,
    });
  }

  const visibleEntries = useMemo(() => {
    if (category === CORE) return entries.filter((e) => CORE_SET.has(e.category));
    if (category === RULES) {
      return entries.filter((e) => e.category === "story-bible" || e.category === "glossary");
    }
    return entries;
  }, [entries, category]);
  const entryById = useMemo(
    () => new Map(entries.map((e) => [e.id, e])),
    [entries],
  );
  const inboxProposals = useMemo(
    () => proposals.filter((p) => p.state === "conflicted" || p.state === "pending"),
    [proposals],
  );
  const pendingInboxCount = useMemo(
    () => inboxProposals.filter((p) => p.state === "pending").length,
    [inboxProposals],
  );
  const conflictedInboxCount = inboxProposals.length - pendingInboxCount;
  const total = Object.values(counts).reduce((a, b) => a + b, 0);
  const coreTotal = CORE_CATEGORIES.reduce((sum, c) => sum + (counts[c] ?? 0), 0);
  const rulesTotal = (counts["story-bible"] ?? 0) + (counts.glossary ?? 0);
  const currentCount =
    category === ALL
      ? total
      : category === CORE
        ? coreTotal
        : category === RULES
          ? rulesTotal
          : (counts[category] ?? 0);
  const allSelected = visibleEntries.length > 0 && visibleEntries.every((e) => selectedIds.has(e.id));

  return (
    <div ref={rootRef} className="mx-auto w-full max-w-7xl space-y-3 px-4 py-4 lg:px-6">
      <ProjectNav projectId={projectId} />
      <header className="flex flex-wrap items-center justify-between gap-2 rounded-xl border bg-card px-4 py-3">
        <div className="min-w-0 space-y-0.5">
          <h1 className="truncate text-lg font-semibold tracking-tight">
            {projectName} · 故事记忆
          </h1>
          <p className="hidden text-xs text-muted-foreground lg:block">
            5 大核心资产：可直接粘贴设定文档跳过逐章分析，也可抽样生成文风指南或展开 AI 提取。
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <MemoryImportDialog
            projectId={projectId}
            triggerVariant="default"
            onImported={() => {
              void load(category, query);
            }}
          />
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="outline" size="sm" disabled={styleRunning || styleBusy}>
                {styleRunning || styleBusy ? (
                  <Loader2 className="size-4 animate-spin" aria-hidden />
                ) : (
                  <Sparkles className="size-4" aria-hidden />
                )}
                AI 提取记忆
                <ChevronDown className="size-3.5 opacity-60" aria-hidden />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem
                disabled={chapters.length === 0}
                onSelect={() => void handleSampleStyle()}
              >
                <Feather className="size-4" />
                抽样生成文风指南（1 次请求）
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => setExtractDrawerOpen(true)}>
                <Sparkles className="size-4" />
                AI 提取原著记忆（全书/区间/针对性）
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          <Button variant="secondary" size="sm" asChild>
            <Link href={`/projects/${projectId}/continuation`}>
              去续写
              <ArrowRight className="size-4" aria-hidden />
            </Link>
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button variant="ghost" size="icon-sm" aria-label="更多记忆操作">
                <MoreHorizontal className="size-4" />
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem asChild>
                <a href={`/api/projects/${projectId}/memory/export`}>
                  <Download className="size-4" />
                  导出全部记忆
                </a>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </header>

      {styleRunning && styleRun && (
        <div
          role="status"
          aria-live="polite"
          className="flex items-center justify-between gap-3 rounded-xl border bg-card px-4 py-2.5 text-xs"
        >
          <div className="flex items-center gap-2">
            <Loader2 className="size-3.5 animate-spin text-primary" />
            <span>正在抽样原著代表章节生成《文风指南》（仅 1 次请求）…</span>
          </div>
          <span className="font-mono text-muted-foreground">进行中</span>
        </div>
      )}

      <Tabs value={tab} onValueChange={(v) => setTab(v as typeof tab)} className="gap-4">
        <TabsList>
          <TabsTrigger value="entries">故事记忆 {coreTotal}</TabsTrigger>
          <TabsTrigger value="inbox">
            待处理提案
            {inboxProposals.length > 0 && (
              <Badge
                variant="outline"
                className={cn("ml-1", toneClass(conflictedInboxCount > 0 ? "warning" : "info"))}
              >
                {inboxProposals.length}
              </Badge>
            )}
          </TabsTrigger>
          <TabsTrigger value="knowledge">人物认知 {initialKnowledge.length}</TabsTrigger>
          <TabsTrigger value="conflicts">
            同键并存
            {conflicts.length > 0 && (
              <Badge variant="outline" className={cn("ml-1", toneClass("warning"))}>
                {conflicts.length}
              </Badge>
            )}
          </TabsTrigger>
        </TabsList>

        <TabsContent value="entries" className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex flex-wrap items-center gap-2">
              <div className="relative w-full max-w-xs sm:w-64">
                <Search
                  className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"
                  aria-hidden
                />
                <Input
                  value={query}
                  onChange={(e) => onQueryChange(e.target.value)}
                  placeholder="搜索标题、键或内容"
                  className="pl-8"
                  aria-label="搜索记忆条目"
                />
              </div>
              <div className="flex items-center gap-1 rounded-md border bg-card p-0.5 text-xs" role="group" aria-label="记忆分层筛选">
                {(
                  [
                    [ALL, "全部"],
                    ["original", "原著记忆"],
                    ["creation", "创作记忆"],
                  ] as const
                ).map(([value, label]) => (
                  <button
                    key={value}
                    type="button"
                    onClick={() => selectLayer(value)}
                    className={cn(
                      "rounded px-2.5 py-1 transition-colors",
                      layer === value
                        ? "bg-primary text-primary-foreground"
                        : "text-muted-foreground hover:bg-muted",
                    )}
                  >
                    {label}
                  </button>
                ))}
              </div>
              {layer === "creation" && plans.length > 0 && (
                <select
                  aria-label="按方向筛选创作记忆"
                  value={planFilter}
                  onChange={(e) => selectPlanFilter(e.target.value)}
                  className="h-8 max-w-[200px] truncate rounded-md border bg-background px-2 text-xs"
                >
                  <option value={ALL}>全部方向</option>
                  {plans.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.direction.slice(0, 24)}
                    </option>
                  ))}
                </select>
              )}
            </div>
            <Button onClick={openCreate}>
              <Plus className="size-4" />
              新建条目
            </Button>
          </div>

          <div ref={entriesPanelRef} className="grid min-h-0 gap-4 md:grid-cols-[220px_minmax(0,1fr)]">
            <aside aria-label="记忆分类" className="min-h-0">
              <div className="space-y-3 rounded-lg border bg-card p-1.5 md:h-full md:overflow-y-auto md:overscroll-contain">
                <div className="space-y-0.5">
                  <p className="px-2.5 pt-1 pb-1 text-[11px] font-medium text-muted-foreground">
                    核心记忆（直接参与续写）
                  </p>
                  <CategoryButton
                    active={category === CORE}
                    label="全部核心记忆"
                    count={coreTotal}
                    onClick={() => selectCategory(CORE)}
                  />
                  {FIVE_CORE_GROUPS.map((group) => {
                    const groupCount = group.categories.reduce(
                      (sum, c) => sum + (counts[c] ?? 0),
                      0,
                    );
                    return (
                      <CategoryButton
                        key={group.id}
                        active={category === group.id}
                        label={group.label}
                        count={groupCount}
                        onClick={() => selectCategory(group.id)}
                      />
                    );
                  })}
                </div>
                <div className="space-y-0.5 border-t pt-2">
                  <p className="px-2.5 pt-0.5 pb-1 text-[11px] font-medium text-muted-foreground">
                    后台检索索引（不干扰主列表）
                  </p>
                  {INDEX_CATEGORIES.map((c) => (
                    <CategoryButton
                      key={c}
                      active={category === c}
                      label={c === "chapter-note" ? "章节笔记索引" : MEMORY_CATEGORY[c]}
                      count={counts[c] ?? 0}
                      onClick={() => selectCategory(c)}
                    />
                  ))}
                  <CategoryButton
                    active={category === ALL}
                    label="全部（含索引）"
                    count={total}
                    onClick={() => selectCategory(ALL)}
                  />
                </div>
              </div>
            </aside>

            <section aria-label="记忆条目区域" aria-busy={loading} className="relative h-[420px] min-h-0 min-w-0 overflow-hidden rounded-lg border bg-card md:h-auto">
              <div className="absolute inset-0 flex min-h-0 flex-col">
                <div className="flex shrink-0 items-center justify-between gap-3 border-b px-3 py-2.5 text-xs text-muted-foreground" role="status">
                  <div className="flex items-center gap-3">
                    <span>共 {currentCount} 条</span>
                    {visibleEntries.length > 0 && (
                      <label className="flex cursor-pointer items-center gap-1.5">
                        <Checkbox
                          checked={allSelected}
                          onCheckedChange={(checked) =>
                            setSelectedIds(checked ? new Set(visibleEntries.map((e) => e.id)) : new Set())
                          }
                        />
                        全选当前列表
                      </label>
                    )}
                    {selectedIds.size > 0 && (
                      <Button
                        variant="destructive"
                        size="sm"
                        disabled={deleting}
                        onClick={() => setConfirmBulkDelete(true)}
                      >
                        <Trash2 className="size-3.5" aria-hidden />
                        删除所选（{selectedIds.size}）
                      </Button>
                    )}
                  </div>
                  {loading ? <span className="flex items-center gap-1.5"><Loader2 className="size-3 animate-spin" aria-hidden />加载中…</span> : <span>{category === CORE ? "核心记忆列表（已隐藏章节笔记）" : "条目列表"}</span>}
                </div>
                <div ref={entriesScrollRef} role="region" aria-label="记忆条目列表" tabIndex={0} className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-3 [overflow-anchor:none] [scrollbar-gutter:stable] focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring">
              {visibleEntries.length === 0 && (
                <div className="rounded-lg border border-dashed p-10 text-center">
                  <p className="text-sm text-muted-foreground">
                    {query.trim() ? "没有匹配的记忆条目。" : "该分类下暂无记忆条目。"}
                  </p>
                  <Button variant="outline" className="mt-4" onClick={openCreate}>
                    <Plus className="size-4" />
                    新建条目
                  </Button>
                </div>
              )}
              {visibleEntries.length > 0 && (
                <>
                  <ul role="list" className="space-y-2.5">
                    {visibleEntries.map((e) => (
                      <li key={e.id} data-entry-id={e.id}>
                        <div className="flex items-start gap-3 rounded-lg border bg-card p-4">
                          <Checkbox
                            className="mt-1"
                            aria-label={`选择 ${e.title || e.key || "记忆条目"}`}
                            checked={selectedIds.has(e.id)}
                            onCheckedChange={() => toggleSelected(e.id)}
                          />
                          <button
                            type="button"
                            onClick={() => openEdit(e)}
                            className={cn(
                              "min-w-0 flex-1 rounded-md text-left transition-colors hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                              flashEntryId === e.id && "ring-2 ring-warning",
                            )}
                          >
                            <div className="flex items-start justify-between gap-3">
                              <div className="min-w-0 space-y-1">
                                <div className="flex flex-wrap items-center gap-1.5">
                                  <span className="font-medium">
                                    {e.title || e.key || "（无标题）"}
                                  </span>
                                  {(category === CORE || category === ALL) && (
                                    <Badge variant="secondary" className="text-xs">
                                      {MEMORY_CATEGORY[e.category]}
                                    </Badge>
                                  )}
                                  <Badge
                                    variant="outline"
                                    className={cn("text-xs", toneClass(MEMORY_STATUS_TONE[e.status] ?? "muted"))}
                                  >
                                    {MEMORY_STATUS[e.status]}
                                  </Badge>
                                  {e.layer === "creation" && (
                                    <Badge variant="outline" className={cn("text-xs", toneClass("info"))}>
                                      {formatMemoryScopeLabel(e)}
                                    </Badge>
                                  )}
                                  {e.revision > 1 && (
                                    <span className="font-mono text-xs text-muted-foreground">
                                      v{e.revision}
                                    </span>
                                  )}
                                </div>
                                <p className="line-clamp-3 text-sm leading-relaxed text-muted-foreground">
                                  {e.content}
                                </p>
                                {e.citations.length > 0 && (
                                  <p className="flex flex-wrap items-center gap-1 pt-0.5">
                                    {e.citations.slice(0, 3).map((c, i) => (
                                      <span
                                        key={i}
                                        className="inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-xs text-muted-foreground"
                                      >
                                        <MapPin className="size-3" aria-hidden />第 {c.chapterIndex} 章
                                      </span>
                                    ))}
                                    {e.citations.length > 3 && (
                                      <span className="text-xs text-muted-foreground">
                                        +{e.citations.length - 3} 章
                                      </span>
                                    )}
                                  </p>
                                )}
                              </div>
                              <span className="shrink-0 text-xs text-muted-foreground">
                                {dateFmt.format(new Date(e.updatedAt))}
                              </span>
                            </div>
                          </button>
                        </div>
                      </li>
                    ))}
                  </ul>
                </>
              )}
                </div>
              </div>
            </section>
          </div>
        </TabsContent>

        <TabsContent value="inbox" className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="text-sm text-muted-foreground">
              集中处理待审阅与冲突提案（共 {inboxProposals.length} 条{conflictedInboxCount > 0 ? `，其中 ${conflictedInboxCount} 条与人工修改冲突` : ""}）。
            </p>
            <div className="flex items-center gap-2">
              {pendingInboxCount > 0 && (
                <Button size="sm" disabled={Boolean(proposalBusy)} onClick={() => void acceptAllPending()}>
                  {proposalBusy === "accept-all" ? <Loader2 className="size-4 animate-spin" /> : <Check className="size-4" />}
                  全部采纳待审阅（{pendingInboxCount}）
                </Button>
              )}
              <Button variant="outline" size="sm" disabled={Boolean(proposalBusy)} onClick={() => void refreshProposals()}>
                <RotateCcw className="size-4" />
                刷新
              </Button>
            </div>
          </div>

          {inboxProposals.length === 0 ? (
            <div className="rounded-lg border border-dashed p-10 text-center">
              <p className="text-sm text-muted-foreground">
                暂无待处理提案。开启自动采纳时，无冲突的新记忆会直接写入故事记忆，只有与人工编辑冲突的条目会留在这里等待裁决。
              </p>
            </div>
          ) : (
            <ul role="list" className="space-y-3">
              {inboxProposals.map((p) => {
                const existing = p.targetEntryId ? entryById.get(p.targetEntryId) ?? null : null;
                const busy = proposalBusy === p.id;
                return (
                  <li key={p.id} className="space-y-3 rounded-lg border bg-card p-4">
                    <div className="flex flex-wrap items-center gap-2">
                      <Badge
                        variant="outline"
                        className={toneClass(p.state === "conflicted" ? "warning" : "info")}
                      >
                        {p.state === "conflicted" ? "冲突待裁决" : "待审阅"}
                      </Badge>
                      <Badge variant="secondary" className="text-xs">
                        {MEMORY_CATEGORY[p.category]}
                      </Badge>
                      <span className="font-medium">{p.title || p.key || "（无标题）"}</span>
                      {p.layer === "creation" && (
                        <Badge variant="outline" className={cn("text-xs", toneClass("info"))}>
                          {p.planTitle ? `创作记忆 · ${p.planTitle}` : "创作记忆"}
                        </Badge>
                      )}
                      {p.draftLabel && (
                        <Badge variant="outline" className="text-xs font-normal">
                          来自 {p.draftLabel}
                        </Badge>
                      )}
                    </div>

                    {p.state === "conflicted" && p.reason && (
                      <p className="flex items-center gap-1.5 text-xs text-warning">
                        <ShieldAlert className="size-3.5 shrink-0" aria-hidden />
                        {p.reason}
                      </p>
                    )}

                    {p.state === "conflicted" && existing ? (
                      <div className="grid gap-3 md:grid-cols-2">
                        <div className="space-y-1 rounded-md border bg-muted/30 p-3">
                          <p className="text-xs font-medium text-muted-foreground">
                            当前已保存版本（v{existing.revision} · 人工修改）
                          </p>
                          <p className="text-sm whitespace-pre-wrap">{existing.content}</p>
                        </div>
                        <div className="space-y-1 rounded-md border border-warning/40 bg-warning/5 p-3">
                          <p className="text-xs font-medium text-warning">新提取提案</p>
                          <p className="text-sm whitespace-pre-wrap">{p.content}</p>
                        </div>
                      </div>
                    ) : (
                      <p className="text-sm whitespace-pre-wrap text-muted-foreground">{p.content}</p>
                    )}

                    <div className="flex flex-wrap items-center justify-end gap-2">
                      {p.state === "conflicted" ? (
                        <>
                          {existing && (
                            <Button
                              variant="outline"
                              size="sm"
                              disabled={busy}
                              onClick={() => openEdit(existing)}
                            >
                              <Pencil className="size-3.5" />
                              编辑现有条目
                            </Button>
                          )}
                          <Button
                            variant="outline"
                            size="sm"
                            disabled={busy}
                            onClick={() => void resolveProposal(p.id, "reject")}
                          >
                            <X className="size-3.5" />
                            保留现有（忽略提案）
                          </Button>
                          <Button
                            size="sm"
                            disabled={busy}
                            onClick={() => void resolveProposal(p.id, "force-accept")}
                          >
                            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Check className="size-3.5" />}
                            采用新提案（覆盖现有）
                          </Button>
                        </>
                      ) : (
                        <>
                          <Button
                            variant="ghost"
                            size="sm"
                            disabled={busy}
                            onClick={() => void resolveProposal(p.id, "reject")}
                          >
                            <X className="size-3.5" />
                            忽略
                          </Button>
                          <Button
                            size="sm"
                            disabled={busy}
                            onClick={() => void resolveProposal(p.id, "accept")}
                          >
                            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Check className="size-3.5" />}
                            采纳
                          </Button>
                        </>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
          )}
        </TabsContent>

        <TabsContent value="knowledge">
          <KnowledgePanel key={initialKnowledge.map((item) => `${item.id}:${item.relation}:${item.infoItem}`).join(";")} projectId={projectId} initialKnowledge={initialKnowledge} />
        </TabsContent>

        <TabsContent value="conflicts" className="space-y-3">
          {conflicts.length === 0 ? (
            <div className="rounded-lg border border-dashed p-10 text-center">
              <p className="text-sm text-muted-foreground">
                未发现键冲突。同一分类下「当前」条目共用同一键时会在此提示审阅。
              </p>
            </div>
          ) : (
            conflicts.map((group) => (
              <div key={`${group.category}::${group.key}`} className="rounded-lg border bg-card p-4">
                <h3 className="flex flex-wrap items-center gap-2 text-sm font-medium">
                  <TriangleAlert className="size-4 text-warning" aria-hidden />
                  <Badge variant="secondary" className="text-xs">
                    {MEMORY_CATEGORY[group.category]}
                  </Badge>
                  <span className="font-mono text-xs text-muted-foreground">{group.key}</span>
                  <span className="text-xs text-muted-foreground">
                    {group.entries.length} 条并存
                  </span>
                </h3>
                <ul role="list" className="mt-3 space-y-2">
                  {group.entries.map((e) => (
                    <li key={e.id}>
                      <button
                        type="button"
                        onClick={() => openEdit(e)}
                        className="w-full rounded-md border p-3 text-left transition-colors hover:bg-muted/50 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
                      >
                        <p className="flex flex-wrap items-center gap-2">
                          <span className="font-medium">{e.title || "（无标题）"}</span>
                          <Badge
                            variant="outline"
                            className={toneClass(MEMORY_STATUS_TONE[e.status] ?? "muted")}
                          >
                            {MEMORY_STATUS[e.status]}
                          </Badge>
                          <span className="font-mono text-xs text-muted-foreground">
                            v{e.revision}
                          </span>
                        </p>
                        <p className="mt-1 line-clamp-2 text-sm text-muted-foreground">{e.content}</p>
                      </button>
                    </li>
                  ))}
                </ul>
              </div>
            ))
          )}
        </TabsContent>
      </Tabs>

      {editor && (
        <MemoryEditor
          projectId={projectId}
          chapters={chapters}
          entry={editor.entry}
          defaultCategory={editor.category}
          onClose={() => setEditor(null)}
          onSaved={afterMutate}
          onDeleted={afterMutate}
        />
      )}

      <AlertDialog open={confirmBulkDelete} onOpenChange={setConfirmBulkDelete}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>删除所选的 {selectedIds.size} 条记忆？</AlertDialogTitle>
            <AlertDialogDescription>
              将同时删除这些条目的全部历史版本；人工编辑版本也会一并删除，且无法恢复。相关待审阅提案会被标记为已忽略。
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={deleting}>取消</AlertDialogCancel>
            <AlertDialogAction
              disabled={deleting}
              onClick={(e) => { e.preventDefault(); void bulkDelete(); }}
            >
              {deleting ? "删除中…" : "确认删除"}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      {extractDrawerOpen && (
        <div
          className="fixed inset-x-0 bottom-0 top-14 z-40 flex justify-end bg-black/40 backdrop-blur-[1px]"
          role="dialog"
          aria-modal="true"
          aria-label="AI 提取原著记忆"
        >
          <div className="flex h-full w-full max-w-4xl flex-col border-l bg-background shadow-xl">
            <div className="flex items-center justify-between border-b bg-card px-5 py-3.5">
              <div>
                <h2 className="text-base font-semibold">AI 提取原著记忆</h2>
                <p className="text-xs text-muted-foreground">
                  支持全书/指定区间分批理解、针对性检索理解与全书统合；完成后自动同步回故事记忆列表。
                </p>
              </div>
              <Button
                variant="outline"
                size="sm"
                onClick={() => {
                  setExtractDrawerOpen(false);
                  void Promise.all([refreshProposals(), load(category, query, layer, planFilter)]);
                }}
              >
                <X className="size-4" />
                关闭并刷新记忆
              </Button>
            </div>
            <div className="flex-1 overflow-y-auto">
              <AnalysisPanel
                projectId={projectId}
                projectName={projectName}
                chapters={analysisChapters}
                profiles={profiles}
                tasks={analysisTasks}
                initialProposals={proposals}
                initialCounts={counts}
                initialRun={initialAnalysisRun}
                taskRuns={analysisTaskRuns}
                totalMemory={total}
                hasMemory={total > 0}
                initialStage={initialAnalysisRun?.taskType ?? null}
                analysisProfileId={analysisProfileId}
              />
            </div>
          </div>
        </div>
      )}

      <CloudAuthorizeDialog
        open={styleAuthOpen}
        preview={stylePreview}
        authorizing={styleAuthorizing}
        onOpenChange={setStyleAuthOpen}
        onConfirm={() => void confirmStyleAuthorize()}
      />
    </div>
  );
}

function CategoryButton({
  active,
  label,
  count,
  onClick,
}: {
  active: boolean;
  label: string;
  count: number;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-current={active ? "true" : undefined}
      onClick={onClick}
      className={cn(
        "flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-2 text-sm transition-colors",
        "focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
        active
          ? "bg-accent font-medium text-accent-foreground"
          : "text-muted-foreground hover:bg-muted hover:text-foreground",
      )}
    >
      <span className="truncate">{label}</span>
      <span className="shrink-0 font-mono text-xs tabular-nums">{count}</span>
    </button>
  );
}
