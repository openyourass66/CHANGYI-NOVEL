-- SQLite schema shared with the existing application.

CREATE TABLE "AnalysisRun" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "taskType" TEXT NOT NULL,
    "inputRangeJson" TEXT NOT NULL DEFAULT '{}',
    "modelProfileId" TEXT,
    "promptVersion" TEXT,
    "status" TEXT NOT NULL DEFAULT 'pending',
    "error" TEXT,
    "usageJson" TEXT NOT NULL DEFAULT '{}',
    "progressJson" TEXT NOT NULL DEFAULT '{}',
    "authorizedAt" DATETIME,
    "canceledAt" DATETIME,
    "startedAt" DATETIME,
    "finishedAt" DATETIME,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "AnalysisRun_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "AnalysisRun_modelProfileId_fkey" FOREIGN KEY ("modelProfileId") REFERENCES "ModelProfile" ("id") ON DELETE SET NULL ON UPDATE CASCADE
);

CREATE TABLE "Chapter" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "sourceDocumentId" TEXT NOT NULL,
    "volumeNumber" INTEGER,
    "volumeTitle" TEXT,
    "rawTitle" TEXT NOT NULL,
    "normalizedIndex" INTEGER NOT NULL,
    "content" TEXT NOT NULL,
    "startOffset" INTEGER NOT NULL,
    "endOffset" INTEGER NOT NULL,
    "sortOrder" INTEGER NOT NULL,
    "splitMethod" TEXT NOT NULL DEFAULT 'auto',
    "parseConfidence" REAL NOT NULL DEFAULT 1,
    "flagsJson" TEXT NOT NULL DEFAULT '[]',
    "analysisStatus" TEXT NOT NULL DEFAULT 'pending',
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "Chapter_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "Chapter_sourceDocumentId_fkey" FOREIGN KEY ("sourceDocumentId") REFERENCES "SourceDocument" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "CharacterKnowledge" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "characterName" TEXT NOT NULL,
    "infoItem" TEXT NOT NULL,
    "relation" TEXT NOT NULL,
    "sourceJson" TEXT NOT NULL DEFAULT '[]',
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "CharacterKnowledge_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "ContinuationPlan" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "direction" TEXT NOT NULL,
    "summary" TEXT,
    "outlineJson" TEXT NOT NULL DEFAULT '[]',
    "relatedThreadsJson" TEXT NOT NULL DEFAULT '[]',
    "status" TEXT NOT NULL DEFAULT 'draft',
    "version" INTEGER NOT NULL DEFAULT 1,
    "startChapterId" TEXT,
    "startChapterNumber" INTEGER,
    "creationRequirement" TEXT NOT NULL DEFAULT '',
    "branchMode" TEXT NOT NULL DEFAULT 'follow_mainline',
    "refEndChapterNumber" INTEGER,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "ContinuationPlan_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "ContinuityIssue" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "draftId" TEXT,
    "category" TEXT NOT NULL,
    "severity" TEXT NOT NULL DEFAULT 'info',
    "description" TEXT NOT NULL,
    "evidenceJson" TEXT NOT NULL DEFAULT '[]',
    "status" TEXT NOT NULL DEFAULT 'open',
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "ContinuityIssue_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "ContinuityIssue_draftId_fkey" FOREIGN KEY ("draftId") REFERENCES "DraftChapter" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "DraftChapter" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "planId" TEXT,
    "index" INTEGER NOT NULL,
    "title" TEXT,
    "content" TEXT NOT NULL,
    "outlineItemJson" TEXT NOT NULL DEFAULT '{}',
    "version" INTEGER NOT NULL DEFAULT 1,
    "continuityCheckJson" TEXT NOT NULL DEFAULT '{}',
    "memoryUpdateStatus" TEXT NOT NULL DEFAULT 'none',
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "DraftChapter_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "DraftChapter_planId_fkey" FOREIGN KEY ("planId") REFERENCES "ContinuationPlan" ("id") ON DELETE SET NULL ON UPDATE CASCADE
);

CREATE TABLE "MemoryEntry" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "category" TEXT NOT NULL,
    "key" TEXT,
    "title" TEXT,
    "content" TEXT NOT NULL,
    "status" TEXT NOT NULL DEFAULT 'unknown',
    "sourceCitationsJson" TEXT NOT NULL DEFAULT '[]',
    "layer" TEXT NOT NULL DEFAULT 'original',
    "planId" TEXT,
    "sourceChaptersJson" TEXT NOT NULL DEFAULT '[]',
    "isUserEdited" BOOLEAN NOT NULL DEFAULT false,
    "revision" INTEGER NOT NULL DEFAULT 1,
    "isCurrent" BOOLEAN NOT NULL DEFAULT true,
    "supersedesId" TEXT,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "MemoryEntry_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "MemoryProposal" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "runId" TEXT,
    "chapterId" TEXT,
    "draftId" TEXT,
    "kind" TEXT NOT NULL,
    "category" TEXT NOT NULL,
    "key" TEXT,
    "title" TEXT,
    "content" TEXT NOT NULL,
    "status" TEXT NOT NULL,
    "citationsJson" TEXT NOT NULL DEFAULT '[]',
    "layer" TEXT NOT NULL DEFAULT 'original',
    "planId" TEXT,
    "sourceChaptersJson" TEXT NOT NULL DEFAULT '[]',
    "targetEntryId" TEXT,
    "reason" TEXT,
    "state" TEXT NOT NULL DEFAULT 'pending',
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL,
    CONSTRAINT "MemoryProposal_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "MemoryProposal_draftId_fkey" FOREIGN KEY ("draftId") REFERENCES "DraftChapter" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "ModelProfile" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "provider" TEXT NOT NULL,
    "model" TEXT NOT NULL,
    "baseUrl" TEXT,
    "apiKeyEncrypted" TEXT,
    "isLocal" BOOLEAN NOT NULL DEFAULT false,
    "isDefault" BOOLEAN NOT NULL DEFAULT false,
    "taskUsageJson" TEXT NOT NULL DEFAULT '{}',
    "statusNote" TEXT,
    "lastCheckedAt" DATETIME,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL
);

CREATE TABLE "NovelProject" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "name" TEXT NOT NULL,
    "language" TEXT NOT NULL DEFAULT 'zh',
    "genre" TEXT,
    "preferencesJson" TEXT NOT NULL DEFAULT '{}',
    "ownerId" TEXT,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    "updatedAt" DATETIME NOT NULL
);

CREATE TABLE "SourceCitation" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "chapterId" TEXT,
    "startOffset" INTEGER,
    "endOffset" INTEGER,
    "excerpt" TEXT,
    "anchor" TEXT,
    "createdAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "SourceCitation_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE,
    CONSTRAINT "SourceCitation_chapterId_fkey" FOREIGN KEY ("chapterId") REFERENCES "Chapter" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE TABLE "SourceDocument" (
    "id" TEXT NOT NULL PRIMARY KEY,
    "projectId" TEXT NOT NULL,
    "fileName" TEXT NOT NULL,
    "format" TEXT NOT NULL,
    "storedPath" TEXT NOT NULL,
    "contentHash" TEXT NOT NULL,
    "encoding" TEXT,
    "byteSize" INTEGER NOT NULL,
    "isReadOnly" BOOLEAN NOT NULL DEFAULT true,
    "importedAt" DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "SourceDocument_projectId_fkey" FOREIGN KEY ("projectId") REFERENCES "NovelProject" ("id") ON DELETE CASCADE ON UPDATE CASCADE
);

CREATE INDEX "AnalysisRun_projectId_status_idx" ON "AnalysisRun"("projectId", "status");

CREATE INDEX "Chapter_projectId_sortOrder_idx" ON "Chapter"("projectId", "sortOrder");

CREATE INDEX "Chapter_sourceDocumentId_idx" ON "Chapter"("sourceDocumentId");

CREATE INDEX "CharacterKnowledge_projectId_characterName_idx" ON "CharacterKnowledge"("projectId", "characterName");

CREATE INDEX "ContinuationPlan_projectId_status_idx" ON "ContinuationPlan"("projectId", "status");

CREATE INDEX "ContinuityIssue_draftId_idx" ON "ContinuityIssue"("draftId");

CREATE INDEX "ContinuityIssue_projectId_status_idx" ON "ContinuityIssue"("projectId", "status");

CREATE INDEX "DraftChapter_projectId_index_idx" ON "DraftChapter"("projectId", "index");

CREATE INDEX "MemoryEntry_projectId_category_isCurrent_idx" ON "MemoryEntry"("projectId", "category", "isCurrent");

CREATE INDEX "MemoryEntry_scope_idx" ON "MemoryEntry"("projectId", "layer", "planId", "category", "isCurrent");

CREATE INDEX "MemoryEntry_projectId_key_idx" ON "MemoryEntry"("projectId", "key");

CREATE INDEX "MemoryProposal_draftId_idx" ON "MemoryProposal"("draftId");

CREATE INDEX "MemoryProposal_projectId_state_idx" ON "MemoryProposal"("projectId", "state");

CREATE INDEX "MemoryProposal_scope_idx" ON "MemoryProposal"("projectId", "layer", "planId", "state");

CREATE INDEX "MemoryProposal_runId_idx" ON "MemoryProposal"("runId");

CREATE INDEX "ModelProfile_isDefault_idx" ON "ModelProfile"("isDefault");

CREATE INDEX "NovelProject_ownerId_idx" ON "NovelProject"("ownerId");

CREATE INDEX "SourceCitation_chapterId_idx" ON "SourceCitation"("chapterId");

CREATE INDEX "SourceCitation_projectId_idx" ON "SourceCitation"("projectId");

CREATE INDEX "SourceDocument_projectId_idx" ON "SourceDocument"("projectId");
