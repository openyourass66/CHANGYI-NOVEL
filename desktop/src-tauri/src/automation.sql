CREATE TABLE IF NOT EXISTS NativeAutomationSettings (
 projectId TEXT PRIMARY KEY REFERENCES NovelProject(id) ON DELETE CASCADE,
 autoAccept INTEGER NOT NULL DEFAULT 1,
 autoSynthesis INTEGER NOT NULL DEFAULT 1,
 sound INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS NativeWorkflow (
 id TEXT PRIMARY KEY,
 projectId TEXT NOT NULL REFERENCES NovelProject(id) ON DELETE CASCADE,
 kind TEXT NOT NULL,
 status TEXT NOT NULL DEFAULT 'running',
 stepsJson TEXT NOT NULL,
 step INTEGER NOT NULL DEFAULT 0,
 runId TEXT,
 configJson TEXT NOT NULL,
 error TEXT,
 notified INTEGER NOT NULL DEFAULT 0,
 createdAt INTEGER NOT NULL,
 updatedAt INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS NativeWorkflow_active ON NativeWorkflow(projectId) WHERE status='running';
CREATE TABLE IF NOT EXISTS NativeTaskNotice (
 runId TEXT NOT NULL REFERENCES AnalysisRun(id) ON DELETE CASCADE,
 status TEXT NOT NULL,
 PRIMARY KEY(runId,status)
);
CREATE TABLE IF NOT EXISTS NativeGlobalAutomation (
 id INTEGER PRIMARY KEY CHECK(id=1),
 autoAccept INTEGER NOT NULL DEFAULT 1,
 autoSynthesis INTEGER NOT NULL DEFAULT 1
);
INSERT OR IGNORE INTO NativeGlobalAutomation(id,autoAccept,autoSynthesis)
 SELECT 1,COALESCE(MIN(autoAccept),1),COALESCE(MIN(autoSynthesis),1) FROM NativeAutomationSettings;
CREATE TABLE IF NOT EXISTS NativeSettingMigration (
 id INTEGER PRIMARY KEY
);
UPDATE NativeGlobalAutomation SET autoAccept=0
 WHERE id=1 AND NOT EXISTS (SELECT 1 FROM NativeSettingMigration WHERE id=1);
INSERT OR IGNORE INTO NativeSettingMigration(id) VALUES(1);
UPDATE NativeGlobalAutomation SET autoAccept=1
 WHERE id=1 AND NOT EXISTS (SELECT 1 FROM NativeSettingMigration WHERE id=2);
INSERT OR IGNORE INTO NativeSettingMigration(id) VALUES(2);
CREATE TABLE IF NOT EXISTS NativeAnalysisSettings (
 id INTEGER PRIMARY KEY CHECK(id=1),
 modelProfileId TEXT,
 batchSize INTEGER NOT NULL DEFAULT 3,
 concurrency INTEGER NOT NULL DEFAULT 2,
 skipAnalyzed INTEGER NOT NULL DEFAULT 1,
 onDemandUnderstanding INTEGER NOT NULL DEFAULT 0,
 onDemandMaxCalls INTEGER NOT NULL DEFAULT 1,
 onDemandMaxChars INTEGER NOT NULL DEFAULT 8000
);
INSERT OR IGNORE INTO NativeAnalysisSettings(id,modelProfileId,batchSize,concurrency,skipAnalyzed)
 VALUES(1,NULL,3,2,1);
CREATE TABLE IF NOT EXISTS NativeWork (
 id TEXT PRIMARY KEY,
 workflowId TEXT NOT NULL UNIQUE,
 title TEXT NOT NULL,
 sourceProjectId TEXT REFERENCES NovelProject(id) ON DELETE SET NULL,
 sourceProjectName TEXT NOT NULL,
 direction TEXT NOT NULL,
 generatedAt INTEGER NOT NULL,
 deletedAt INTEGER,
 startChapterId TEXT,
 startChapterNumber INTEGER
);
CREATE TABLE IF NOT EXISTS NativeWorkChapter (
 id TEXT PRIMARY KEY,
 workId TEXT NOT NULL REFERENCES NativeWork(id) ON DELETE CASCADE,
 "index" INTEGER NOT NULL,
 title TEXT,
 content TEXT NOT NULL,
 UNIQUE(workId,"index")
);
CREATE TABLE IF NOT EXISTS NativeDirectionWork (
 planId TEXT PRIMARY KEY REFERENCES ContinuationPlan(id) ON DELETE CASCADE,
 workId TEXT NOT NULL UNIQUE REFERENCES NativeWork(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS NativeWorkSuperseded (
 workId TEXT PRIMARY KEY REFERENCES NativeWork(id) ON DELETE CASCADE,
 currentWorkId TEXT NOT NULL REFERENCES NativeWork(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS NativeWorkflowWork (
 workflowId TEXT PRIMARY KEY REFERENCES NativeWorkflow(id) ON DELETE CASCADE,
 workId TEXT NOT NULL REFERENCES NativeWork(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS NativeWorkMemory (
 id TEXT PRIMARY KEY,
 workId TEXT NOT NULL REFERENCES NativeWork(id) ON DELETE CASCADE,
 chapterIndex INTEGER NOT NULL,
 sourceProposalId TEXT NOT NULL,
 payloadJson TEXT NOT NULL,
 UNIQUE(workId,sourceProposalId)
);
CREATE TABLE IF NOT EXISTS NativeWorkMerge (
 workId TEXT PRIMARY KEY REFERENCES NativeWork(id) ON DELETE CASCADE,
 projectId TEXT REFERENCES NovelProject(id) ON DELETE SET NULL,
 mergedAt INTEGER NOT NULL,
 chapterCount INTEGER NOT NULL,
 memoryAdded INTEGER NOT NULL,
 memoryConflicts INTEGER NOT NULL,
 memorySkipped INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS NativeWorkMergeChapter (
 workId TEXT NOT NULL REFERENCES NativeWork(id) ON DELETE CASCADE,
 chapterIndex INTEGER NOT NULL,
 -- Keep the target identifier if the original chapter is deleted so later merges can detect the conflict.
 targetChapterId TEXT NOT NULL,
 chapterNumber INTEGER NOT NULL,
 PRIMARY KEY(workId, chapterIndex)
);
CREATE TABLE IF NOT EXISTS NativePlanNumbering (
 planId TEXT PRIMARY KEY REFERENCES ContinuationPlan(id) ON DELETE CASCADE,
 firstNumber INTEGER NOT NULL CHECK(firstNumber>0)
);
CREATE TABLE IF NOT EXISTS NativeWorkNumbering (
 workId TEXT PRIMARY KEY REFERENCES NativeWork(id) ON DELETE CASCADE,
 firstNumber INTEGER NOT NULL CHECK(firstNumber>0)
);
CREATE TABLE IF NOT EXISTS NativeProjectFork (
 projectId TEXT PRIMARY KEY REFERENCES NovelProject(id) ON DELETE CASCADE,
 sourceProjectId TEXT NOT NULL,
 snapshotJson TEXT NOT NULL,
 requestId TEXT,
 requestHash TEXT,
 statsJson TEXT,
 UNIQUE(sourceProjectId, requestId)
);
CREATE TABLE IF NOT EXISTS NativeCreationSettings (
 projectId TEXT PRIMARY KEY REFERENCES NovelProject(id) ON DELETE CASCADE,
 startChapterId TEXT REFERENCES Chapter(id) ON DELETE SET NULL,
 requirement TEXT NOT NULL DEFAULT '',
 branchMode TEXT NOT NULL DEFAULT 'follow_mainline',
 autoFixMode TEXT NOT NULL DEFAULT 'error_only' CHECK(autoFixMode IN ('error_only', 'none', 'all')),
 batchReview INTEGER NOT NULL DEFAULT 1 CHECK(batchReview IN (0, 1)),
 batchMemory INTEGER NOT NULL DEFAULT 1 CHECK(batchMemory IN (0, 1)),
 coreMemoryFirst INTEGER NOT NULL DEFAULT 1 CHECK(coreMemoryFirst IN (0, 1)),
 maxChaptersPerRun INTEGER NOT NULL DEFAULT 30 CHECK(typeof(maxChaptersPerRun) = 'integer' AND maxChaptersPerRun BETWEEN 1 AND 100),
 targetDraftChars INTEGER NOT NULL DEFAULT 2000 CHECK(typeof(targetDraftChars) = 'integer' AND targetDraftChars BETWEEN 1000 AND 6000),
 updatedAt INTEGER NOT NULL
);
