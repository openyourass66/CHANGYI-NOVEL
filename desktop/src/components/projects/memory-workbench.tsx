"use client";

import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { notify } from "@/components/operation-prompt";
import { Download, Loader2, MapPin, Plus, Search, Trash2, TriangleAlert } from "lucide-react";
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
import { MemoryEditor, type ChapterOption } from "@/components/projects/memory-editor";
import { MemoryImportDialog } from "@/components/projects/memory-import-dialog";
import { KnowledgePanel } from "@/components/projects/knowledge-panel";
import { ProjectNav } from "@/components/projects/project-nav";

type MemoryListResponse = {
  entries: MemoryEntryView[];
  counts: Record<string, number>;
  conflicts: KeyConflict[];
  error?: string;
};

const ALL = "all" as const;
type CategoryFilter = MemoryCategory | typeof ALL;

const dateFmt = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});

const CATEGORIES = Object.keys(MEMORY_CATEGORY) as MemoryCategory[];

export function MemoryWorkbench({
  projectId,
  projectName,
  initialEntries,
  initialCounts,
  initialConflicts,
  initialKnowledge,
  chapters,
  plans = [],
  focusEntryId = null,
}: {
  projectId: string;
  projectName: string;
  initialEntries: MemoryEntryView[];
  initialCounts: Record<string, number>;
  initialConflicts: KeyConflict[];
  initialKnowledge: KnowledgeView[];
  chapters: ChapterOption[];
  plans?: { id: string; direction: string }[];
  /** 由 ?entry= 传入时，进入页面后滚动到该条目并短暂高亮。 */
  focusEntryId?: string | null;
}) {
  const [entries, setEntries] = useState(initialEntries);
  const [counts, setCounts] = useState(initialCounts);
  const [conflicts, setConflicts] = useState(initialConflicts);
  const [category, setCategory] = useState<CategoryFilter>(ALL);
  const [layer, setLayer] = useState<MemoryLayer | typeof ALL>(ALL);
  const [planFilter, setPlanFilter] = useState<string>(ALL);
  const [query, setQuery] = useState("");
  const [tab, setTab] = useState<"entries" | "knowledge" | "conflicts">("entries");
  const [loading, setLoading] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [deleting, setDeleting] = useState(false);
  const [confirmBulkDelete, setConfirmBulkDelete] = useState(false);
  const [flashEntryId, setFlashEntryId] = useState<string | null>(focusEntryId);
  const [editor, setEditor] = useState<{
    entry: MemoryEntryView | null;
    category: MemoryCategory;
  } | null>(null);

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
        if (nextCategory !== ALL) p.set("category", nextCategory);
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

  function openCreate() {
    setEditor({ entry: null, category: category === ALL ? CATEGORIES[0] : category });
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

  const total = Object.values(counts).reduce((a, b) => a + b, 0);
  const currentCount = category === ALL ? total : (counts[category] ?? 0);
  const allSelected = entries.length > 0 && entries.every((e) => selectedIds.has(e.id));

  return (
    <div ref={rootRef} className="mx-auto w-full max-w-7xl space-y-5 px-4 py-6 lg:px-6">
      <ProjectNav projectId={projectId} />
      <header className="flex flex-wrap items-start justify-between gap-4">
        <div className="space-y-1.5">
          <h1 className="text-2xl font-semibold tracking-tight">{projectName}</h1>
          <p className="text-sm text-muted-foreground">
            故事记忆 · 明述与推断分列，出处可回溯到原文；更新生成新版本，人工修改不被覆盖。
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <MemoryImportDialog
            projectId={projectId}
            onImported={() => {
              void load(category, query);
            }}
          />
          <Button variant="outline" size="sm" asChild>
            <a href={`/api/projects/${projectId}/memory/export`}>
              <Download className="size-4" aria-hidden />
              导出记忆（Markdown）
            </a>
          </Button>
        </div>
      </header>

      <Tabs value={tab} onValueChange={(v) => setTab(v as typeof tab)} className="gap-4">
        <TabsList>
          <TabsTrigger value="entries">记忆条目 {total}</TabsTrigger>
          <TabsTrigger value="knowledge">人物认知 {initialKnowledge.length}</TabsTrigger>
          <TabsTrigger value="conflicts">
            冲突审阅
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
              <div className="rounded-lg border bg-card p-1.5 md:h-full md:overflow-y-auto md:overscroll-contain">
                <CategoryButton
                  active={category === ALL}
                  label="全部"
                  count={total}
                  onClick={() => selectCategory(ALL)}
                />
                {CATEGORIES.map((c) => (
                  <CategoryButton
                    key={c}
                    active={category === c}
                    label={MEMORY_CATEGORY[c]}
                    count={counts[c] ?? 0}
                    onClick={() => selectCategory(c)}
                  />
                ))}
              </div>
            </aside>

            <section aria-label="记忆条目区域" aria-busy={loading} className="relative h-[420px] min-h-0 min-w-0 overflow-hidden rounded-lg border bg-card md:h-auto">
              <div className="absolute inset-0 flex min-h-0 flex-col">
                <div className="flex shrink-0 items-center justify-between gap-3 border-b px-3 py-2.5 text-xs text-muted-foreground" role="status">
                  <div className="flex items-center gap-3">
                    <span>共 {currentCount} 条</span>
                    {entries.length > 0 && (
                      <label className="flex cursor-pointer items-center gap-1.5">
                        <Checkbox
                          checked={allSelected}
                          onCheckedChange={(checked) =>
                            setSelectedIds(checked ? new Set(entries.map((e) => e.id)) : new Set())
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
                  {loading ? <span className="flex items-center gap-1.5"><Loader2 className="size-3 animate-spin" aria-hidden />加载中…</span> : <span>条目列表</span>}
                </div>
                <div ref={entriesScrollRef} role="region" aria-label="记忆条目列表" tabIndex={0} className="min-h-0 flex-1 overflow-y-auto overscroll-contain p-3 [overflow-anchor:none] [scrollbar-gutter:stable] focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring">
              {entries.length === 0 && (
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
              {entries.length > 0 && (
                <>
                  <ul role="list" className="space-y-3">
                    {entries.map((e) => (
                      <li key={e.id} data-entry-id={e.id}>
                        <div className="flex items-start gap-3 rounded-lg border bg-card p-5">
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
                                <div className="flex flex-wrap items-center gap-2">
                                  <span className="font-medium">
                                    {e.title || e.key || "（无标题）"}
                                  </span>
                                  <Badge
                                    variant="outline"
                                    className={toneClass(MEMORY_STATUS_TONE[e.status] ?? "muted")}
                                  >
                                    {MEMORY_STATUS[e.status]}
                                  </Badge>
                                  <Badge variant="secondary" className="text-xs">
                                    {MEMORY_CATEGORY[e.category]}
                                  </Badge>
                                  <Badge
                                    variant="outline"
                                    className={cn(
                                      "text-xs",
                                      e.layer === "creation" ? toneClass("info") : "text-muted-foreground",
                                    )}
                                  >
                                    {formatMemoryScopeLabel(e)}
                                  </Badge>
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
                                  <p className="flex flex-wrap items-center gap-1 pt-1">
                                    {e.citations.map((c, i) => (
                                      <span
                                        key={i}
                                        className="inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-xs text-muted-foreground"
                                      >
                                        <MapPin className="size-3" aria-hidden />第 {c.chapterIndex} 章
                                      </span>
                                    ))}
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
