<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  analyzeAudioFile,
  analyzeLive,
  asrPushAudio,
  asrStart,
  asrStop,
  checkAgyAuth,
  confirmDanger,
  createCandidateInPosition,
  createPosition,
  detectLocalClis,
  exportCandidateWithFormat,
  exportPositionResults,
  exportPositionWithFormat,
  generateFinalReport,
  importAudioFromPath,
  importResumesFromPaths,
  jjAskLibrary,
  jjCheckConnection,
  jjInterviewAssess,
  jjJdOptimize,
  jjJdParse,
  jjListLibraries,
  jjResumeMatch,
  listModels,
  loadConfig,
  loadPositions,
  openFileInOs,
  parseJdToRubric,
  parseResumeAi,
  pickAndImportAudioForCandidate,
  pickAndImportResumesToPosition,
  isResumeFile,
  pickAndReplaceCandidatePdf,
  pickJdFile,
  resetConfig,
  saveConfig,
  savePositions,
  setHudMode,
  subscribeAsrEvents,
  subscribeNativeFileDrop,
  takeStorageNotices,
  testAsrConnection,
  testEngine,
  vpClear,
  vpDelete,
  vpEnroll,
  vpList,
  vpRename,
  checkUpdate,
  installUpdate,
  openReleasesPage,
} from "./api";
import { version as APP_VERSION } from "../package.json";
import { IS_MAC, listAudioInputDevices, PcmRecorder, recordVoiceprintSample } from "./audio";
import DoubtBar from "./components/DoubtBar.vue";
import ExportBar from "./components/ExportBar.vue";
import PositionResults from "./components/PositionResults.vue";
import RoundResult from "./components/RoundResult.vue";
import DimensionEditor from "./components/DimensionEditor.vue";
import {
  defaultDimensions,
  dimScore,
  dimsOf,
  isRated,
  keepDimensionKeys,
  newDimension,
  normalizeDimensions,
  weightedAvg,
  weightShare,
} from "./dimensions";
import RoundStepper from "./components/RoundStepper.vue";
import {
  currentRound,
  finishRound,
  hasRecord,
  mergeSignals,
  openDoubts,
  relabelOptions,
  resolveDoubt,
  revertRound,
  ROUND_KEYS,
  ROUND_LABELS,
  roundCells,
  roundIndex,
  roundTarget,
  startRound,
  type RoundCell,
} from "./rounds";
import type {
  AppConfig,
  AudioDeviceItem,
  Candidate,
  CliToolStatus,
  ExportFormat,
  JjLibraryAskResult,
  JjLibrarySummary,
  JjMeInfo,
  ModelList,
  ModelOption,
  Position,
  ScoreDimension,
  RadarSignal,
  RoundConclusion,
  RoundKey,
  Rubric,
  UpdateInfo,
  VoiceprintSummary,
} from "./types";

type TabId = "cockpit" | "leaderboard" | "rubric" | "settings";
type SettingsSubTab = "models" | "jjcore" | "strategy" | "asr" | "general";

const activeTab = ref<TabId>("cockpit");
const settingsSubTab = ref<SettingsSubTab>("models");
const parsingCandIds = ref<string[]>([]);
const failedCandIds = ref<string[]>([]);
const hudMode = ref(false);
const listening = ref(false);
const audioLevel = ref(0);
const elapsedSec = ref(0);
/** 本场收听绑定的候选人；切换查看对象不影响录音、转写和自动分析的归属 */
const sessionCandId = ref("");
const livePartialText = ref("");
const partialText = computed(() =>
  sessionCandId.value === currentCand.value?.id ? livePartialText.value : ""
);
/** 当前查看的候选人是否就是正在收听的那位 */
const listeningHere = computed(() => listening.value && sessionCandId.value === currentCand.value?.id);
let startingListen = false;
/** 数据读取/保存异常，常驻显示直到恢复 */
const storageError = ref("");
const storageNotice = ref("");

const updateInfo = ref<UpdateInfo | null>(null);
const updateModalOpen = ref(false);
const checkingUpdate = ref(false);
const updateProgress = ref(-1); // -1 表示未在升级
const updateError = ref("");
const positionsLoaded = ref(false);
const audioMode = ref<"single" | "dual">("single");
const autoAnalyze = ref(true);
const voiceprints = ref<VoiceprintSummary[]>([]);
const usableVoiceprints = computed(() => voiceprints.value.filter((v) => !v.outdated));
const outdatedVoiceprints = computed(() => voiceprints.value.filter((v) => v.outdated));
const enrollingRemain = ref(0);

const analyzing = ref(false);
const parsingResume = ref(false);
const generatingReport = ref(false);
const analyzingAudio = ref(false);
const reconstructBackup = ref<{ candId: string; utterances: Candidate["utterances"] } | null>(null);
const testingEngine = ref(false);
const detectingCli = ref(false);
const parsingJd = ref(false);
const optimizingJd = ref(false);
const testingJj = ref(false);
const recalculatingJj = ref(false);
const jjMe = ref<JjMeInfo | null>(null);
const jjStatusText = ref("");
const kbModalOpen = ref(false);
const kbList = ref<JjLibrarySummary[]>([]);
const kbSelectedCode = ref("");
const kbQuestion = ref("");
const kbAsking = ref(false);
const kbAnswer = ref<JjLibraryAskResult | null>(null);
const vetoRulesText = ref("");
const antiFraudText = ref("");
const analysisMeta = ref("");
const autoAnalyzeError = ref("");
const cheatCollapsed = ref(false);
const focusCollapsed = ref(false);
const lastAnalyzeAt = ref(0);
const asrStatusMsg = ref("");
const asrError = ref("");
const systemAudioSilent = ref(false);
const SYSTEM_AUDIO_HINT =
  "还没有收到对方的声音。如果对方已经在说话，请到「系统设置 → 隐私与安全性 → 录屏与系统录音」允许 Interview Copilot，然后停止并重新开始收听。";
const vpModalOpen = ref(false);
const vpNewName = ref("");
const vpScriptIdx = ref(0);
const vpLiveLevel = ref(0);
const vpEditingId = ref("");
const vpEditingName = ref("");
const listenTestModalOpen = ref(false);
const micTesting = ref(false);
const micTestRemain = ref(0);
const micTestLevel = ref(0);
const micTestPeak = ref(0);
const micTestStatus = ref("");
const asrTesting = ref(false);
const asrTestResult = ref("");
const asrTestOk = ref<boolean | null>(null);

const VOICE_SCRIPTS = [
  "你好，欢迎参加今天的面试，方便先简单介绍一下自己吗？",
  "平时你在开发里主要用哪些 AI 工具，最顺手的是哪一个？",
  "如果项目需要短期去客户现场驻场支持，你这边怎么看？",
];
const testResult = ref("");
/** 驾驶舱内的选项卡：面试过程 / 面试结果 */
const cockpitTab = ref<"live" | "result">("live");
/** 正在查看的已归档轮次，空表示当前轮次 */
const viewRound = ref<RoundKey | "">("");
/** 收听开始时所在的轮次，迟到的转写和原声结果按它归档 */
let sessionRound: RoundKey = "first";
const resumeModalOpen = ref(false);
const editCandModalOpen = ref(false);
const editCandTargetPosId = ref("");
const audioDeviceModalOpen = ref(false);
const audioDevices = ref<AudioDeviceItem[]>([]);
const uploadingAudio = ref(false);
const dragHoverPosId = ref<string>("");
const dragOverWindow = ref(false);
const showRubricChecklist = ref(false);
const docPaneRef = ref<HTMLElement | null>(null);
const searchInputRef = ref<HTMLInputElement | null>(null);
const newCandModalOpen = ref(false);
const newPosModalOpen = ref(false);
const newPosTitle = ref("");
const exportingFmt = ref<string>("");
const newCandName = ref("");
const newCandAge = ref("");
const newCandSlot = ref("");
const newCandMode = ref<"online" | "offline">("online");
const searchQuery = ref("");
const jdPasteText = ref("");
const jdPdfPath = ref<string | null>(null);
const toast = ref("");

const positions = ref<Position[]>([]);
const selectedPosId = ref<string>("");
const selectedId = ref<string>("");
const rubricQuestionsText = ref("");
const dimsDraft = ref<ScoreDimension[]>(defaultDimensions());
const config = ref<AppConfig | null>(null);
const cliTools = ref<CliToolStatus[]>([]);
const newNoteText = ref("");

const micRecorder = new PcmRecorder();
const displayRecorder = new PcmRecorder();
const autoChannelLabel = IS_MAC ? "自动：本机系统声音（macOS 14.4 及以上）" : "自动：共享会议窗口 / 标签页音频";
let unlisteners: Array<() => void> = [];
let clockTimer: number | null = null;
let autoTimer: number | null = null;
let lastAnalyzedUttCount = 0;

const currentPos = computed(
  () => positions.value.find((p) => p.id === selectedPosId.value) ?? positions.value[0] ?? null
);

const candidates = computed(() => currentPos.value?.candidates ?? []);
const rubric = computed(() => currentPos.value?.rubric ?? null);
const dims = computed(() => dimsOf(rubric.value));

function filteredForPos(pos: Position): Candidate[] {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return pos.candidates;
  return pos.candidates.filter(
    (c) =>
      c.name.toLowerCase().includes(q) ||
      c.role_tag.toLowerCase().includes(q) ||
      c.tier.toLowerCase().includes(q)
  );
}

const currentCand = computed(
  () => candidates.value.find((c) => c.id === selectedId.value) ?? candidates.value[0] ?? null
);

const sessionCand = computed(() => findCandidate(sessionCandId.value));

function findCandidate(id: string): Candidate | null {
  for (const p of positions.value) {
    const c = p.candidates.find((x) => x.id === id);
    if (c) return c;
  }
  return null;
}

function ownerPosition(candId: string): Position | null {
  return positions.value.find((p) => p.candidates.some((c) => c.id === candId)) ?? null;
}

/** 切换候选人时：已经面过的直接看结果，没面的进入面试过程 */
watch(
  () => currentCand.value?.id,
  () => {
    viewRound.value = "";
    const c = currentCand.value;
    cockpitTab.value = c && hasRecord(c) && !listeningHere.value ? "result" : "live";
  }
);

function showLiveRound(tab: "live" | "result" = "live") {
  viewRound.value = "";
  cockpitTab.value = tab;
}

const cells = computed(() => (currentCand.value ? roundCells(currentCand.value, listeningHere.value, dims.value) : []));

/** 结果选项卡展示的记录：查看历史轮次时取归档，否则取当前轮次 */
const resultView = computed(() => {
  const c = currentCand.value;
  if (!c) return null;
  const archived = viewRound.value ? c.rounds?.find((x) => x.key === viewRound.value) : undefined;
  return archived
    ? {
        record: archived,
        key: archived.key,
        dimensions: archived.dimensions?.length ? archived.dimensions : dims.value,
        conclusion: archived.conclusion,
        endedAt: archived.ended_at,
        archived: true,
      }
    : {
        record: c,
        key: currentRound(c),
        dimensions: dims.value,
        conclusion: (c.round_conclusion ?? "") as RoundConclusion,
        endedAt: c.round_ended_at ?? "",
        archived: false,
      };
});

const nextRoundKey = computed<RoundKey | null>(() => {
  const c = currentCand.value;
  return c ? ROUND_KEYS[roundIndex(currentRound(c)) + 1] ?? null : null;
});

/** 分析、终评等结果还没回来时不能换轮，否则会写进新的一轮 */
function roundLocked(c: Candidate): boolean {
  if (listening.value && sessionCandId.value === c.id) {
    showToast("正在收听，请先停止收听");
    return true;
  }
  if (analyzing.value || generatingReport.value || analyzingAudio.value || recalculatingJj.value || uploadingAudio.value) {
    showToast("还有分析在进行，完成后再切换轮次");
    return true;
  }
  return false;
}

async function handleRoundSelect(cell: RoundCell) {
  const c = currentCand.value;
  if (!c) return;
  if (cell.current) {
    showLiveRound(cell.state === "done" || cell.state === "recorded" ? "result" : "live");
  } else if (cell.state === "done") {
    viewRound.value = cell.key;
    cockpitTab.value = "result";
  } else if (!hasRecord(c) && !c.rounds?.length) {
    // 还没开始面试：点哪一轮就从哪一轮开始
    await relabelRound(cell.key);
  } else if (!hasRecord(c)) {
    showToast(`${ROUND_LABELS[currentRound(c)]}还没有内容，可在右侧「本轮是」改成${cell.label}`);
  } else {
    await goToRound(cell.key);
  }
}

async function relabelRound(key: RoundKey) {
  const c = currentCand.value;
  if (!c || key === currentRound(c) || roundLocked(c)) return;
  c.current_round = key;
  showLiveRound(cockpitTab.value);
  await persistAllPositions();
}

async function endCurrentRound() {
  const c = currentCand.value;
  if (!c || roundLocked(c)) return;
  finishRound(c);
  showLiveRound("result");
  await persistAllPositions();
  showToast(`${ROUND_LABELS[currentRound(c)]}已结束，请在结果里选择本轮结论`);
}

async function goToRound(key: RoundKey) {
  const c = currentCand.value;
  if (!c || roundLocked(c)) return;
  startRound(c, key, dims.value);
  if (reconstructBackup.value?.candId === c.id) reconstructBackup.value = null;
  showLiveRound();
  await persistAllPositions();
  const n = openDoubts(c.signals).length;
  showToast(`已进入${ROUND_LABELS[key]}${n ? `，带入 ${n} 条待核实的存疑` : ""}`);
}

async function undoRoundStart() {
  const c = currentCand.value;
  if (!c || roundLocked(c)) return;
  revertRound(c);
  showLiveRound("result");
  await persistAllPositions();
  showToast(`已撤回到${ROUND_LABELS[currentRound(c)]}`);
}

async function setConclusion(conclusion: RoundConclusion) {
  const c = currentCand.value;
  const view = resultView.value;
  if (!c || !view) return;
  const archived = view.archived ? c.rounds?.find((x) => x.key === view.key) : undefined;
  if (archived) archived.conclusion = conclusion;
  else {
    c.round_conclusion = conclusion;
    if (conclusion && !c.round_finished && !listeningHere.value) finishRound(c);
  }
  await persistAllPositions();
}

async function handleResolveDoubt(s: RadarSignal, resolution: "" | "cleared" | "confirmed") {
  if (!currentCand.value) return;
  resolveDoubt(currentCand.value, s, resolution);
  await persistAllPositions();
}

/** 把存疑变成当前焦点追问 */
async function askDoubt(s: RadarSignal) {
  const c = currentCand.value;
  if (!c) return;
  const topic = s.title.replace(/^(存疑|矛盾) · /, "");
  const question = `关于“${/^(风险预警|jj-core)/.test(topic) ? s.detail : topic}”，能具体讲讲当时的情况和你的考虑吗？`;
  c.next_questions = [
    { category: "核实存疑", question, why: s.detail || s.title, watch_for: "", kind: "deep_dive", asked: false },
    ...c.next_questions.filter((q) => q.question !== question),
  ];
  focusCollapsed.value = false;
  await persistAllPositions();
}

async function persistAllPositions() {
  // 读取失败时内存里没有真实数据，此时保存会覆盖用户的原文件
  if (!positionsLoaded.value) throw new Error("岗位数据未成功读取，已停止保存以保护原文件");
  try {
    await savePositions(positions.value);
    storageError.value = "";
  } catch (e) {
    storageError.value = `数据保存失败，最近的改动还没有写入磁盘：${String(e)}`;
    throw e;
  }
}

/** 按岗位红线重建核验清单，同名项保留已有结论 */
function vetoChecksFor(pos: Position, cand: Candidate) {
  const old = cand.veto_checks ?? [];
  return (pos.veto_rules ?? []).map(
    (name) => old.find((v) => v.name === name) ?? { name, status: "pending", note: "" }
  );
}

function syncPosFormTexts(pos: Position) {
  dimsDraft.value = dimsOf(pos.rubric).map((d) => ({ ...d }));
  rubricQuestionsText.value = pos.rubric.custom_questions.join("\n");
  vetoRulesText.value = (pos.veto_rules ?? []).join("\n");
  antiFraudText.value = (pos.anti_fraud_buzzwords ?? []).join("、");
}

function selectPosition(pos: Position, openRubric = false) {
  selectedPosId.value = pos.id;
  syncPosFormTexts(pos);
  if (!pos.candidates.some((c) => c.id === selectedId.value)) {
    selectedId.value = pos.candidates[0]?.id ?? "";
  }
  if (openRubric) activeTab.value = "rubric";
}

function selectCandidateNode(pos: Position, cand: Candidate) {
  selectedPosId.value = pos.id;
  syncPosFormTexts(pos);
  // 自动同步岗位红线到候选人核验清单（v2 口径：红线不计分）
  if (!cand.veto_checks) cand.veto_checks = [];
  for (const rule of pos.veto_rules ?? []) {
    if (!cand.veto_checks.some((v) => v.name === rule)) {
      cand.veto_checks.push({ name: rule, status: "pending", note: "" });
    }
  }
  selectedId.value = cand.id;
  if (!listening.value) autoAnalyzeError.value = "";
  activeTab.value = "cockpit";
}

function backToSession() {
  const cand = sessionCand.value;
  const pos = cand && ownerPosition(cand.id);
  if (cand && pos) selectCandidateNode(pos, cand);
}

async function togglePositionExpand(pos: Position) {
  pos.expanded = !pos.expanded;
  await persistAllPositions();
}

async function handleCreatePosition() {
  try {
    const pos = await createPosition(newPosTitle.value || "新招聘岗位");
    positions.value.unshift(pos);
    selectPosition(pos, true);
    newPosModalOpen.value = false;
    newPosTitle.value = "";
    showToast(`已新建岗位：${pos.title}`);
  } catch (e) {
    showToast(`新建岗位失败：${String(e)}`);
  }
}

async function deletePositionNode(pos: Position) {
  if (positions.value.length <= 1) {
    showToast("至少需保留一个岗位节点");
    return;
  }
  if (listening.value && pos.candidates.some((c) => c.id === sessionCandId.value)) {
    showToast("该岗位下有候选人正在收听，请先停止收听再删除");
    return;
  }
  if (!(await confirmDanger(`确定删除岗位「${pos.title}」及其下 ${pos.candidates.length} 份简历记录吗？`))) {
    return;
  }
  const idx = positions.value.findIndex((p) => p.id === pos.id);
  if (idx !== -1) {
    positions.value.splice(idx, 1);
    await persistAllPositions();
    if (positions.value[0]) selectPosition(positions.value[0]);
    showToast(`已删除岗位：${pos.title}`);
  }
}

function openResumeFor(pos: Position, cand: Candidate) {
  selectCandidateNode(pos, cand);
  resumeModalOpen.value = true;
}

function openEditFor(pos: Position, cand: Candidate) {
  selectCandidateNode(pos, cand);
  editCandTargetPosId.value = pos.id;
  editCandModalOpen.value = true;
}

async function saveEditCandidate() {
  if (!currentPos.value || !currentCand.value) return;
  const srcPos = currentPos.value;
  const cand = currentCand.value;
  if (editCandTargetPosId.value && editCandTargetPosId.value !== srcPos.id) {
    const dstPos = positions.value.find((p) => p.id === editCandTargetPosId.value);
    if (dstPos) {
      const idx = srcPos.candidates.findIndex((c) => c.id === cand.id);
      if (idx !== -1) {
        srcPos.candidates.splice(idx, 1);
        dstPos.expanded = true;
        dstPos.candidates.unshift(cand);
        selectedPosId.value = dstPos.id;
        syncPosFormTexts(dstPos);
        // 红线按新岗位重建；jj-core 结果是按旧岗位画像算的，不能带到新岗位
        cand.veto_checks = vetoChecksFor(dstPos, cand);
        cand.jj_assessment_json = null;
        cand.jj_dim_scores = [];
        cand.score_trail = null;
        if (cand.score_source?.startsWith("jj-core")) cand.score_source = "转岗待重评";
      }
    }
  }
  await persistAllPositions();
  editCandModalOpen.value = false;
  showToast(`已保存候选人信息：${cand.name}`);
}

async function handleOpenOriginalPdf() {
  if (!currentCand.value?.resume_pdf) {
    showToast("该候选人未关联简历原件，可点击「替换/补传简历」上传");
    return;
  }
  try {
    await openFileInOs(currentCand.value.resume_pdf);
  } catch (e) {
    showToast(String(e));
  }
}

async function handleReplacePdf() {
  const pos = currentPos.value;
  const cand = currentCand.value;
  if (!pos || !cand) return;
  try {
    const updated = await pickAndReplaceCandidatePdf(pos.id, cand.id);
    if (updated) {
      cand.resume_pdf = updated.resume_pdf;
      cand.resume_text = updated.resume_text;
      await persistAllPositions();
      showToast("已替换简历并重新提取文本");
    }
  } catch (e) {
    showToast(`替换简历失败：${String(e)}`);
  }
}

async function saveResumeTextEdit() {
  await persistAllPositions();
  showToast("简历正文修改已保存");
}

const activeQuestion = computed(() => {
  const qs = currentCand.value?.next_questions ?? [];
  return qs.find((q) => !q.asked) ?? qs[0] ?? null;
});

const backupQuestions = computed(() => {
  const qs = currentCand.value?.next_questions ?? [];
  const active = activeQuestion.value;
  return qs.filter((q) => !q.asked && q !== active);
});

const rubricCoverage = computed(() => {
  const total = rubric.value?.custom_questions.length ?? 0;
  const coveredSet = new Set(currentCand.value?.covered_rubric_questions ?? []);
  const done = (rubric.value?.custom_questions ?? []).filter((q) => coveredSet.has(q)).length;
  return { done, total };
});

function scrollTranscriptToBottom() {
  void nextTick(() => {
    const el = docPaneRef.value;
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: "smooth" });
  });
}

function closeTopModal(): boolean {
  if (resumeModalOpen.value) {
    resumeModalOpen.value = false;
    return true;
  }
  if (editCandModalOpen.value) {
    editCandModalOpen.value = false;
    return true;
  }
  if (newCandModalOpen.value) {
    newCandModalOpen.value = false;
    return true;
  }
  if (newPosModalOpen.value) {
    newPosModalOpen.value = false;
    return true;
  }
  if (audioDeviceModalOpen.value) {
    audioDeviceModalOpen.value = false;
    return true;
  }
  if (kbModalOpen.value) {
    kbModalOpen.value = false;
    return true;
  }
  if (vpModalOpen.value) {
    vpModalOpen.value = false;
    return true;
  }
  if (listenTestModalOpen.value) {
    listenTestModalOpen.value = false;
    return true;
  }
  return false;
}

function onGlobalKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    if (closeTopModal()) {
      e.preventDefault();
    }
    return;
  }
  const mod = e.metaKey || e.ctrlKey;
  if (!mod) return;
  if (e.key === "Enter" && activeTab.value === "cockpit" && !analyzing.value) {
    e.preventDefault();
    void runLiveAnalysis(false);
  } else if (e.shiftKey && (e.key === "h" || e.key === "H")) {
    e.preventDefault();
    void toggleHud();
  } else if (e.key === "k" || e.key === "K") {
    e.preventDefault();
    searchInputRef.value?.focus();
  }
}

async function copyQuestionText(q: string) {
  await navigator.clipboard?.writeText(q).catch(() => {});
  showToast("追问话术已复制到剪贴板");
}

async function promoteBackupQuestion(idx: number) {
  if (!currentCand.value) return;
  const target = backupQuestions.value[idx];
  if (!target) return;
  const list = currentCand.value.next_questions;
  const realIdx = list.indexOf(target);
  if (realIdx > 0) {
    list.splice(realIdx, 1);
    list.unshift(target);
    await persistAllPositions();
  }
}

async function toggleRubricCovered(qText: string) {
  if (!currentCand.value) return;
  if (!currentCand.value.covered_rubric_questions) {
    currentCand.value.covered_rubric_questions = [];
  }
  const arr = currentCand.value.covered_rubric_questions;
  const idx = arr.indexOf(qText);
  if (idx >= 0) arr.splice(idx, 1);
  else arr.push(qText);
  await persistAllPositions();
}

async function useRubricQuestionNow(qText: string) {
  if (!currentCand.value) return;
  currentCand.value.next_questions.unshift({
    category: "岗位必问母题",
    question: qText,
    why: "来自当前岗位 Rubric 通用母题",
    watch_for: "",
    kind: "blindspot",
    asked: false,
  });
  showRubricChecklist.value = false;
  await persistAllPositions();
}

const elapsedLabel = computed(() => {
  const m = String(Math.floor(elapsedSec.value / 60)).padStart(2, "0");
  const s = String(elapsedSec.value % 60).padStart(2, "0");
  return `${m}:${s}`;
});

function showToast(msg: string, ms = 3400) {
  toast.value = msg;
  setTimeout(() => {
    if (toast.value === msg) toast.value = "";
  }, ms);
}

function formatDimScore(score: number): string {
  return isRated(score) ? score.toFixed(1) : "待评";
}

function avgScore(c: Candidate): string {
  const v = weightedAvg(c.scores, dims.value);
  return v === null ? "待评" : v.toFixed(1);
}

function scoreDeltaInfo(c: Candidate): { from: string; to: string; diff: number; label: string } | null {
  if (!c.initial_scores || c.score_source === "简历初评" || c.score_source?.startsWith("沿用")) return null;
  const from = weightedAvg(c.initial_scores, dims.value);
  const to = weightedAvg(c.scores, dims.value);
  if (from === null || to === null) return null;
  const diff = Number((to - from).toFixed(1));
  const sign = diff > 0 ? "+" : "";
  return {
    from: from.toFixed(1),
    to: to.toFixed(1),
    diff,
    label: `${sign}${diff.toFixed(1)}`,
  };
}

function openJjSettings() {
  activeTab.value = "settings";
  settingsSubTab.value = "jjcore";
}

const jjReady = computed(() => Boolean(config.value?.jj_enabled && config.value?.jj_api_key?.trim()));

const jjCapabilities = computed(() => {
  const enabled = Boolean(config.value?.jj_enabled);
  const hasKey = Boolean(config.value?.jj_api_key?.trim());
  const baseReason = !enabled
    ? "未开启 jj-core 开关"
    : !hasKey
    ? "未填写 API Key"
    : "";
  const engOk = !baseReason && (!jjMe.value || jjMe.value.has_engine);
  const engReason = baseReason || (jjMe.value && !jjMe.value.has_engine ? "Key 缺少 engine 权限" : "已就绪");
  const libOk = !baseReason && (!jjMe.value || jjMe.value.has_library);
  const libReason = baseReason || (jjMe.value && !jjMe.value.has_library ? "Key 缺少 library 权限" : "已就绪");
  const hasV2 = Boolean(currentPos.value?.jj_profile_json);
  return [
    { name: "JD 智能优化 (B-07)", active: engOk, detail: engOk ? "已激活 · 岗位页可一键优化 JD" : engReason },
    { name: "v2 岗位画像与红线", active: engOk, detail: engOk ? (hasV2 ? "已激活 · 当前岗位已绑定 v2 画像" : "已激活 · 岗位页点「AI 自动拆解」生成") : engReason },
    { name: "简历初筛匹配", active: engOk, detail: engOk ? "已激活 · 上传/解析简历自动输出维度与信号" : engReason },
    { name: "面后引擎重算 (From→To)", active: engOk, detail: engOk ? "已激活 · 点「终评」自动重算并消疑" : engReason },
    { name: "红线一票否决 & 防雷栏", active: true, detail: "已激活 · 本地 + jj-core 双模式均可用" },
    { name: "V3 知识库实时查证", active: libOk, detail: libOk ? "已激活 · 驾驶舱顶栏可打开「知识库」" : libReason },
  ];
});

function applyTheme(theme: "dark" | "light") {
  document.documentElement.dataset.theme = theme;
}

async function toggleTheme() {
  if (!config.value) return;
  config.value.theme = config.value.theme === "dark" ? "light" : "dark";
  applyTheme(config.value.theme);
  await saveConfig(config.value);
}

async function toggleHud() {
  hudMode.value = !hudMode.value;
  try {
    await setHudMode(hudMode.value);
  } catch (e) {
    showToast(String(e));
  }
}

async function toggleListening() {
  if (listening.value) {
    await stopListening();
  } else {
    await startListening();
  }
}

async function refreshAudioDevices(askPermission = false) {
  try {
    audioDevices.value = await listAudioInputDevices(askPermission);
    if (askPermission) {
      showToast(`已发现 ${audioDevices.value.length} 个音频输入设备`);
    }
  } catch (e) {
    showToast(`获取音频设备失败：${String(e)}`);
  }
}

async function enrollVoiceprint() {
  if (enrollingRemain.value > 0 || listening.value) return;
  const label = vpNewName.value.trim() || `面试官 ${voiceprints.value.length + 1}`;
  vpLiveLevel.value = 0;
  try {
    showToast(`请照着试音词用自然语速朗读（共 8 秒）…`);
    const b64 = await recordVoiceprintSample(
      8,
      (rem) => {
        enrollingRemain.value = rem;
      },
      config.value?.mic_device_id || undefined,
      (lvl) => {
        vpLiveLevel.value = lvl;
      }
    );
    enrollingRemain.value = 0;
    vpLiveLevel.value = 0;
    const saved = await vpEnroll(label, b64);
    voiceprints.value.push(saved);
    vpNewName.value = "";
    showToast(`已录入面试官声纹：${saved.label}`);
  } catch (e) {
    enrollingRemain.value = 0;
    vpLiveLevel.value = 0;
    showToast(`声纹录入失败：${String(e)}`);
  }
}

async function handleDeleteVoiceprint(vp: VoiceprintSummary) {
  if (!(await confirmDanger(`确定删除面试官「${vp.label}」的声纹记录吗？`))) return;
  try {
    voiceprints.value = await vpDelete(vp.id);
    showToast(`已删除声纹：${vp.label}`);
  } catch (e) {
    showToast(`删除声纹失败：${String(e)}`);
  }
}

function startRenameVp(vp: VoiceprintSummary) {
  vpEditingId.value = vp.id;
  vpEditingName.value = vp.label;
}

async function confirmRenameVp(vp: VoiceprintSummary) {
  const next = vpEditingName.value.trim();
  if (!next) {
    showToast("面试官姓名不能为空");
    return;
  }
  try {
    voiceprints.value = await vpRename(vp.id, next);
    vpEditingId.value = "";
    vpEditingName.value = "";
    showToast(`已重命名为：${next}`);
  } catch (e) {
    showToast(`修改姓名失败：${String(e)}`);
  }
}

function openListenTest() {
  micTestStatus.value = "";
  asrTestResult.value = "";
  asrTestOk.value = null;
  listenTestModalOpen.value = true;
}

async function runMicSelfTest() {
  if (micTesting.value || listening.value) return;
  micTesting.value = true;
  micTestPeak.value = 0;
  micTestLevel.value = 0;
  micTestStatus.value = "请照着上方试音词朗读 5 秒，观察电平条跳动…";
  try {
    await recordVoiceprintSample(
      5,
      (rem) => {
        micTestRemain.value = rem;
      },
      config.value?.mic_device_id || undefined,
      (lvl) => {
        micTestLevel.value = lvl;
        if (lvl > micTestPeak.value) micTestPeak.value = lvl;
      }
    );
    if (micTestPeak.value >= 6) {
      micTestStatus.value = `麦克风拾音正常（峰值音量 ${micTestPeak.value}%）`;
    } else {
      micTestStatus.value = `几乎未检测到人声（峰值 ${micTestPeak.value}%），请点「设备」切换麦克风或检查系统麦克风权限`;
    }
  } catch (e) {
    micTestStatus.value = `麦克风启动失败：${String(e)}`;
  } finally {
    micTesting.value = false;
    micTestRemain.value = 0;
    micTestLevel.value = 0;
  }
}

async function runAsrSelfTest() {
  if (!config.value || asrTesting.value) return;
  asrTesting.value = true;
  asrTestOk.value = null;
  asrTestResult.value = "正在连接阿里云百炼实时 ASR 进行握手测试…";
  try {
    const msg = await testAsrConnection(config.value);
    asrTestOk.value = true;
    asrTestResult.value = msg;
    asrError.value = "";
  } catch (e) {
    asrTestOk.value = false;
    asrTestResult.value = String(e);
  } finally {
    asrTesting.value = false;
  }
}

async function startListeningFromTest() {
  listenTestModalOpen.value = false;
  if (!listening.value) {
    await startListening();
  }
}

async function clearVoiceprints() {
  if (!(await confirmDanger("确定清空所有已录入的面试官声纹吗？"))) return;
  await vpClear();
  voiceprints.value = [];
  showToast("已清空已录入声纹（将使用在线盲聚类区分说话人）");
}

async function startListening() {
  const cand = currentCand.value;
  if (!config.value || !cand || startingListen) return;
  if (cand.round_finished) {
    const label = ROUND_LABELS[currentRound(cand)];
    const hint = nextRoundKey.value ? `如果是下一轮面试，请取消后先点「进入${ROUND_LABELS[nextRoundKey.value]}」。` : "";
    if (!(await confirmDanger(`${label}已经结束，继续收听会把内容追加到${label}。${hint}确定继续吗？`))) return;
    if (startingListen || listening.value) return;
  }
  startingListen = true;
  systemAudioSilent.value = false;
  try {
    const micId = config.value.mic_device_id || undefined;
    const secId = config.value.secondary_device_id || "display";
    if (audioMode.value === "dual") {
      if (secId === "display" && IS_MAC) {
        // 由 asrStart 在后端采集系统声音
      } else if (secId === "display") {
        await displayRecorder.startDisplayAudio((b64) => {
          asrPushAudio("candidate", b64).catch(() => {});
        });
      } else {
        await displayRecorder.startDeviceRaw(secId, (b64) => {
          asrPushAudio("candidate", b64).catch(() => {});
        });
      }
      await micRecorder.startMic(
        (b64) => {
          asrPushAudio("interviewer", b64).catch(() => {});
        },
        (lvl) => {
          audioLevel.value = lvl;
        },
        micId
      );
    } else {
      await micRecorder.startMic(
        (b64) => {
          asrPushAudio("single", b64).catch(() => {});
        },
        (lvl) => {
          audioLevel.value = lvl;
        },
        micId
      );
    }
    sessionCandId.value = cand.id;
    sessionRound = currentRound(cand);
    livePartialText.value = "";
    await asrStart(config.value, cand.id, cand.name, audioMode.value);
    listening.value = true;
    cand.round_finished = false;
    // 面试中把空间让给存疑、追问和实时字幕，需要时可再展开
    cheatCollapsed.value = true;
    if (currentCand.value?.id === cand.id) showLiveRound();
    asrError.value = "";
    elapsedSec.value = 0;
    lastAnalyzedUttCount = cand.utterances.length;
    clockTimer = window.setInterval(() => {
      elapsedSec.value += 1;
    }, 1000);
    const intervalMs = Math.max(8, config.value.auto_analyze_interval_sec) * 1000;
    lastAnalyzeAt.value = 0;
    autoAnalyzeError.value = "";
    autoTimer = window.setInterval(() => {
      if (
        autoAnalyze.value &&
        !analyzing.value &&
        sessionCand.value &&
        sessionCand.value.utterances.length > lastAnalyzedUttCount
      ) {
        void runLiveAnalysis(true, sessionCand.value);
      }
    }, intervalMs);
    showToast(
      audioMode.value === "dual"
        ? "已启动线上双轨（麦克风=面试官 / 对方声音=候选人）"
        : outdatedVoiceprints.value.length
        ? `已启动收听，但 ${outdatedVoiceprints.value.map((v) => v.label).join("、")} 的声纹需要重新录入，暂时无法识别`
        : usableVoiceprints.value.length
        ? "已启动单麦声纹识别（匹配上的是面试官，其余均为候选人）"
        : "已启动单麦收听（未录声纹，第一个说话的人按面试官处理）"
    );
  } catch (e) {
    micRecorder.stop();
    displayRecorder.stop();
    await asrStop().catch(() => {});
    listening.value = false;
    showToast(`启动收听失败：${String(e)}`);
  } finally {
    startingListen = false;
  }
}

async function stopListening() {
  micRecorder.stop();
  displayRecorder.stop();
  listening.value = false;
  systemAudioSilent.value = false;
  audioLevel.value = 0;
  livePartialText.value = "";
  const cand = sessionCand.value;
  if (clockTimer) {
    clearInterval(clockTimer);
    clockTimer = null;
  }
  if (autoTimer) {
    clearInterval(autoTimer);
    autoTimer = null;
  }
  try {
    const savedAudio = await asrStop();
    if (savedAudio && cand) {
      cand.last_audio_path = savedAudio;
      await persistAllPositions();
      showToast("已停止收听，录音已自动归档");
    } else {
      showToast("已停止收听");
    }
  } catch (e) {
    showToast(`停止转写异常：${String(e)}`);
  }
}

async function runLiveAnalysis(silent = false, target?: Candidate) {
  // 先固定分析对象：等待期间用户可能切换到其他候选人
  const c = target ?? currentCand.value;
  const pos = c ? ownerPosition(c.id) : null;
  if (!config.value || !c || !pos || analyzing.value) return;
  const isSession = c.id === sessionCandId.value;
  if (!silent && c.id === currentCand.value?.id) showLiveRound();
  analyzing.value = true;
  try {
    const res = await analyzeLive(
      config.value,
      c,
      pos.rubric,
      isSession ? elapsedSec.value : 0
    );
    // 若尚未记录简历初评基准分，且之前已有评分，先保留一份基准以便对照涨跌
    if (!c.initial_scores && weightedAvg(c.scores, dimsOf(pos.rubric)) !== null) {
      c.initial_scores = JSON.parse(JSON.stringify(c.scores));
    }
    c.progress_summary = res.progress_summary || c.progress_summary;
    c.verdict = res.verdict || c.verdict;
    c.scores = { ...c.scores, ...res.scores };
    c.score_source = `实时分析 · ${res.engine}`;
    if (res.next_questions.length) {
      // 防跳题：自动刷新且开启锁定时，保留当前未问完的主问题，新题进入备选队列
      const curActive = c.next_questions.find((q) => !q.asked);
      if (silent && config.value.q_lock_active_on_refresh && curActive) {
        const deduped = res.next_questions.filter((q) => q.question !== curActive.question);
        c.next_questions = [curActive, ...deduped].slice(0, 6);
      } else {
        c.next_questions = res.next_questions;
      }
    }
    if (res.signals.length) {
      c.signals = mergeSignals(res.signals, c.signals, 16);
    }
    if (isSession) {
      lastAnalyzedUttCount = c.utterances.length;
      lastAnalyzeAt.value = Date.now();
    }
    autoAnalyzeError.value = "";
    analysisMeta.value = `${res.engine} · ${res.latency_ms}ms`;
    await persistAllPositions();
    if (!silent) showToast(`已刷新追问与评分（${res.latency_ms}ms）`);
  } catch (e) {
    const msg = String(e);
    autoAnalyzeError.value = msg;
    showToast(silent ? `自动实时分析失败：${msg}` : `分析失败：${msg}`);
  } finally {
    analyzing.value = false;
  }
}

async function parseCandidateInPosition(pos: Position, cand: Candidate, silent = false) {
  if (!config.value) return;
  if (parsingCandIds.value.includes(cand.id)) return;
  parsingCandIds.value = [...parsingCandIds.value, cand.id];
  failedCandIds.value = failedCandIds.value.filter((id) => id !== cand.id);
  try {
    const meta = await parseResumeAi(config.value, cand, pos.rubric);
    if (meta.name) cand.name = meta.name;
    if (meta.age) cand.age = meta.age;
    if (meta.tier) cand.tier = meta.tier;
    if (meta.role_tag) cand.role_tag = meta.role_tag;
    if (meta.summary) cand.summary = meta.summary;
    if (meta.focus_points.length) cand.focus_points = meta.focus_points;
    if (meta.resume_text) cand.resume_text = meta.resume_text;
    if (meta.starter_questions.length) {
      cand.next_questions = meta.starter_questions.map((q) => ({
        category: "简历开场抽检",
        question: q,
        why: "结合 Rubric 与简历生成的开场追问",
        asked: false,
      }));
    }
    if (meta.scores) {
      const s = meta.scores;
      if (Object.values(s).some((d) => isRated(d.score))) {
        cand.scores = { ...cand.scores, ...s };
        cand.initial_scores = JSON.parse(JSON.stringify(cand.scores));
        cand.score_source = "简历初评";
      }
    }
    // 若已启用 jj-core 且岗位已生成画像，追加面前初筛匹配
    if (config.value.jj_enabled && config.value.jj_api_key && pos.jj_profile_json && cand.resume_text) {
      try {
        const m = await jjResumeMatch(config.value, pos, cand);
        cand.jj_assessment_json = m.jj_assessment_json;
        if (m.dim_scores?.length) {
          cand.jj_dim_scores = m.dim_scores;
        }
        cand.score_source = "jj-core 初筛";
        if (m.signals.length) {
          cand.signals = mergeSignals(m.signals, cand.signals, 16);
        }
        cand.score_trail = {
          from_score: m.score,
          to_score: m.score,
          decision: m.verdict,
          decision_reason: m.summary,
          cleared: [],
          new_checks: [],
        };
      } catch {
        // 初筛失败不影响本地解析结果
      }
    }
    await persistAllPositions();
    if (!silent) showToast(`AI 简历解析完成：${cand.name}（${cand.tier}）`);
  } catch (e) {
    failedCandIds.value = [...failedCandIds.value, cand.id];
    if (!silent) showToast(`简历解析失败（${cand.name}）：${String(e)}`);
  } finally {
    parsingCandIds.value = parsingCandIds.value.filter((id) => id !== cand.id);
  }
}

async function runParseResumeAi() {
  if (!currentPos.value || !currentCand.value || parsingResume.value) return;
  parsingResume.value = true;
  try {
    await parseCandidateInPosition(currentPos.value, currentCand.value, false);
  } finally {
    parsingResume.value = false;
  }
}

async function cycleVetoStatus(idx: number) {
  if (!currentCand.value?.veto_checks) return;
  const item = currentCand.value.veto_checks[idx];
  if (!item) return;
  item.status = item.status === "pending" ? "pass" : item.status === "pass" ? "fail" : "pending";
  await persistAllPositions();
}

async function runJjCheckConnection() {
  if (!config.value || testingJj.value) return;
  testingJj.value = true;
  jjStatusText.value = "正在连接鉴见平台…";
  try {
    const info = await jjCheckConnection(config.value);
    jjMe.value = info;
    jjStatusText.value = `已连接 ${info.service_version} · ${info.app_name}${
      info.scopes.length ? `（权限：${info.scopes.join(", ")}）` : ""
    }`;
    showToast("jj-core 连接验证成功");
    if (info.has_library) {
      kbList.value = await jjListLibraries(config.value).catch(() => []);
      if (kbList.value[0] && !kbSelectedCode.value) kbSelectedCode.value = kbList.value[0].code;
    }
  } catch (e) {
    jjMe.value = null;
    jjStatusText.value = `连接失败：${String(e)}`;
    showToast("jj-core 连接失败，请检查地址与 Key");
  } finally {
    testingJj.value = false;
  }
}

async function handleJjOptimizeJd() {
  if (!config.value || !currentPos.value || optimizingJd.value) return;
  if (!jdPasteText.value.trim()) {
    showToast("请先粘贴原始 JD 文本");
    return;
  }
  optimizingJd.value = true;
  try {
    const optimized = await jjJdOptimize(config.value, currentPos.value.title, jdPasteText.value);
    jdPasteText.value = optimized;
    showToast("jj-core 已结合 B-07 模板优化 JD");
  } catch (e) {
    showToast(`优化 JD 失败：${String(e)}`);
  } finally {
    optimizingJd.value = false;
  }
}

async function openKbLookup() {
  kbModalOpen.value = true;
  if (config.value && !kbList.value.length && config.value.jj_enabled && config.value.jj_api_key) {
    try {
      kbList.value = await jjListLibraries(config.value);
      if (kbList.value[0]) kbSelectedCode.value = kbList.value[0].code;
    } catch (e) {
      showToast(`获取 V3 知识库失败：${String(e)}`);
    }
  }
}

async function runKbAsk() {
  if (!config.value || !kbSelectedCode.value || !kbQuestion.value.trim() || kbAsking.value) return;
  kbAsking.value = true;
  kbAnswer.value = null;
  try {
    kbAnswer.value = await jjAskLibrary(config.value, kbSelectedCode.value, kbQuestion.value.trim());
  } catch (e) {
    showToast(`知识库查证失败：${String(e)}`);
  } finally {
    kbAsking.value = false;
  }
}

async function runJjLiveRecalc() {
  const pos = currentPos.value;
  const cand = currentCand.value;
  if (!config.value || !pos || !cand || recalculatingJj.value) return;
  if (!jjReady.value) {
    showToast("请先在「全局设置 → 鉴见平台 jj-core」启用并填写 API Key");
    return;
  }
  if (!pos.jj_profile_json) {
    showToast("当前岗位尚未生成 v2 岗位画像，请先到「岗位列表 / JD」点 AI 自动拆解");
    return;
  }
  recalculatingJj.value = true;
  try {
    const res = await jjInterviewAssess(config.value, pos, cand);
    cand.score_trail = res.trail;
    if (res.dim_scores?.length) {
      cand.jj_dim_scores = res.dim_scores;
    }
    cand.score_source = "jj-core 实时重算";
    if (res.trail.decision) cand.verdict = res.trail.decision;
    await persistAllPositions();
    showToast(
      `jj-core 已按当前对话重算（${res.trail.from_score.toFixed(1)} → ${res.trail.to_score.toFixed(1)}）`
    );
  } catch (e) {
    showToast(`jj-core 重算失败：${String(e)}`);
  } finally {
    recalculatingJj.value = false;
  }
}

/** 终评生成后本轮视为结束，并直接打开结果；仍在收听时不打断 */
function finishReportedRound(cand: Candidate) {
  if (listening.value && sessionCandId.value === cand.id) return;
  if (!cand.round_finished) finishRound(cand);
  if (currentCand.value?.id === cand.id) showLiveRound("result");
}

async function runGenerateReport() {
  const pos = currentPos.value;
  const cand = currentCand.value;
  if (!config.value || !pos || !cand || generatingReport.value) return;
  generatingReport.value = true;
  try {
    if (config.value.jj_enabled && config.value.jj_api_key && pos.jj_profile_json) {
      try {
        const res = await jjInterviewAssess(config.value, pos, cand);
        cand.score_trail = res.trail;
        if (res.dim_scores?.length) {
          cand.jj_dim_scores = res.dim_scores;
        }
        cand.score_source = "jj-core 引擎重算";
        if (res.trail.decision) cand.verdict = res.trail.decision;
        if (res.report_md) cand.final_report = res.report_md;
        finishReportedRound(cand);
        await persistAllPositions();
        showToast(
          `jj-core 引擎重算完成（${res.trail.from_score.toFixed(1)} → ${res.trail.to_score.toFixed(1)}）`
        );
        return;
      } catch (jjErr) {
        showToast(`jj-core 重算回退本地终评：${String(jjErr)}`);
      }
    }
    const report = await generateFinalReport(config.value, cand, pos.rubric);
    cand.final_report = report.report_md;
    finishReportedRound(cand);
    await persistAllPositions();
    showToast([`${cand.name} 的 6 节结构化终评报告已生成`, report.fallback_note].filter(Boolean).join(" · "));
  } catch (e) {
    showToast(`生成终评失败：${String(e)}`);
  } finally {
    generatingReport.value = false;
  }
}

async function undoAudioReconstruct() {
  if (!currentCand.value || !reconstructBackup.value) return;
  if (reconstructBackup.value.candId !== currentCand.value.id) return;
  currentCand.value.utterances = reconstructBackup.value.utterances;
  reconstructBackup.value = null;
  await persistAllPositions();
  showToast("已恢复重构前的原始对话实录");
}

async function runAudioCalibration() {
  const cand = currentCand.value;
  if (!config.value || !cand || analyzingAudio.value) return;
  if (!cand.last_audio_path) {
    showToast("当前候选人尚无归档录音，请先完成一次收听或上传录音");
    return;
  }
  analyzingAudio.value = true;
  try {
    const res = await analyzeAudioFile(
      config.value,
      cand.last_audio_path,
      cand
    );
    const msgs: string[] = [];
    if (res.fallback_note) msgs.push(res.fallback_note);
    if (res.utterances?.length) {
      // 备份重构前记录（支持一键撤销），并用原声重听重构的清晰多面试官对话替换
      reconstructBackup.value = {
        candId: cand.id,
        utterances: JSON.parse(JSON.stringify(cand.utterances)),
      };
      cand.utterances = res.utterances;
      msgs.push(`已重听并重构 ${res.utterances.length} 轮清晰对话`);
    }
    if (res.signals?.length) {
      const before = new Set(cand.signals);
      cand.signals = mergeSignals(res.signals, cand.signals, 24);
      msgs.push(`新增 ${cand.signals.filter((x) => !before.has(x)).length} 条校准信号`);
    }
    await persistAllPositions();
    if (currentCand.value?.id === cand.id) scrollTranscriptToBottom();
    if (msgs.length) {
      showToast(`原声复核完成：${msgs.join(" · ")}`);
      if (!analyzing.value) {
        void runLiveAnalysis(true, cand);
      }
    } else {
      showToast("原声复核完成，未发现明显异常");
    }
  } catch (e) {
    showToast(`原声复核失败：${String(e)}`);
  } finally {
    analyzingAudio.value = false;
  }
}

async function runCliDetect() {
  detectingCli.value = true;
  try {
    cliTools.value = await detectLocalClis();
    const okCount = cliTools.value.filter((t) => t.available).length;
    showToast(`检测完成：发现 ${okCount}/${cliTools.value.length} 个可用本地工具`);
  } catch (e) {
    showToast(`检测失败：${String(e)}`);
  } finally {
    detectingCli.value = false;
  }
}

async function runTestEngine() {
  if (!config.value || testingEngine.value) return;
  testingEngine.value = true;
  testResult.value = "正在发送连通性探针…";
  try {
    const msg = await testEngine(config.value);
    testResult.value = msg;
    showToast("引擎连通性测试通过");
  } catch (e) {
    testResult.value = `测试失败：${String(e)}`;
    showToast("引擎连通性测试失败，请查看提示");
  } finally {
    testingEngine.value = false;
  }
}

// 百炼当前推荐的千问模型；原声复核需要能听录音的 Omni 系列
const QWEN_TEXT_MODELS: ModelOption[] = [
  { id: "qwen3.7-plus", label: "qwen3.7-plus（均衡）" },
  { id: "qwen4-max", label: "qwen4-max（效果最好）" },
  { id: "qwen3.8-flash", label: "qwen3.8-flash（成本最低）" },
];
const QWEN_AUDIO_MODELS: ModelOption[] = [
  { id: "qwen3.8-omni-flash", label: "qwen3.8-omni-flash（官方推荐）" },
  { id: "qwen3.5-omni-plus", label: "qwen3.5-omni-plus" },
];

const emptyModelList = (note = ""): ModelList => ({ models: [], recommended: "", note });
const engineModels = ref<ModelList>(emptyModelList());
const openaiModels = ref<ModelList>(emptyModelList());
const openaiModelManual = ref(false);
const loadingModels = ref(false);
const switchingEngine = ref(false);
let modelListsLoaded = false;
let engineModelsReq = 0;
let openaiModelsReq = 0;

/** 已保存的模型不在列表里时仍然显示出来，避免下拉框变成空白 */
function modelOptions(list: ModelList, current: string): ModelOption[] {
  if (!current || list.models.some((m) => m.id === current)) return list.models;
  return [{ id: current, label: `${current}（当前配置，不在列表中）` }, ...list.models];
}

/** 返回 false 表示期间又发起了新的查询，本次结果已作废 */
async function loadEngineModels(): Promise<boolean> {
  if (!config.value) return false;
  const req = ++engineModelsReq;
  let list = emptyModelList();
  // OpenAI 兼容引擎只使用下方单独的模型项
  if (config.value.analyzer_backend !== "openai_compatible") {
    loadingModels.value = true;
    try {
      list = await listModels(config.value);
    } catch (e) {
      list = emptyModelList(`读取模型列表失败：${String(e)}`);
    }
  }
  if (req !== engineModelsReq) return false;
  engineModels.value = list;
  loadingModels.value = false;
  return true;
}

async function loadOpenaiModels() {
  if (!config.value) return;
  const req = ++openaiModelsReq;
  let list: ModelList;
  if (!config.value.openai_api_key.trim()) {
    list = emptyModelList("填写 API Key 后自动获取模型列表");
  } else {
    try {
      list = await listModels({ ...config.value, analyzer_backend: "openai_compatible" });
    } catch (e) {
      list = emptyModelList(String(e));
    }
  }
  if (req !== openaiModelsReq) return;
  openaiModels.value = list;
  openaiModelManual.value = !!config.value.openai_api_key.trim() && !list.models.length;
}

function refreshModelLists() {
  modelListsLoaded = true;
  return Promise.all([loadEngineModels(), loadOpenaiModels()]);
}

/** 切换引擎：换成该引擎的可执行路径与模型，避免沿用上一个引擎的配置 */
async function handleEngineChange() {
  const cfg = config.value;
  if (!cfg) return;
  cfg.custom_cli_path = cliTools.value.find((t) => t.id === cfg.analyzer_backend)?.path ?? "";
  switchingEngine.value = true;
  engineModels.value = emptyModelList();
  if (!(await loadEngineModels())) return;
  switchingEngine.value = false;
  if (cfg.analyzer_backend === "openai_compatible") return;
  const { models, recommended } = engineModels.value;
  const known = (id: string) => models.some((m) => m.id === id);
  if (!known(cfg.text_model)) cfg.text_model = recommended;
  if (!known(cfg.parse_model)) cfg.parse_model = recommended;
  // 原声复核只支持 agy，其他引擎下保留原值
  if (cfg.analyzer_backend === "agy" && !known(cfg.audio_model)) cfg.audio_model = recommended;
}

watch([activeTab, settingsSubTab], () => {
  if (!modelListsLoaded && config.value && activeTab.value === "settings" && settingsSubTab.value === "models") {
    void refreshModelLists();
  }
});

function pickCliAsBackend(tool: CliToolStatus) {
  if (!config.value || tool.category !== "ai_cli") return;
  config.value.analyzer_backend = tool.id;
  void handleEngineChange();
  showToast(`已切换主引擎为 ${tool.name}，请点击保存`);
}

async function handleSaveConfig() {
  if (!config.value) return;
  try {
    config.value = await saveConfig(config.value);
    applyTheme(config.value.theme);
    showToast("引擎与模型配置已保存");
  } catch (e) {
    showToast(`保存失败：${String(e)}`);
  }
}

async function handleResetConfig() {
  config.value = await resetConfig();
  applyTheme(config.value.theme);
  switchingEngine.value = false;
  void refreshModelLists();
  showToast("已恢复默认配置");
}

/** 改名的维度如果已有评分，由用户决定沿用还是重新评；返回要保存的维度，校验不通过返回 null */
async function confirmDimensions(pos: Position): Promise<ScoreDimension[] | null> {
  const next = dimsDraft.value.map((d) => ({ ...d, name: d.name.trim(), criteria: d.criteria.trim() }));
  if (next.some((d) => !d.name)) {
    showToast("有评分维度没有填写名称，请补充或删除");
    return null;
  }
  if (new Set(next.map((d) => d.name)).size !== next.length) {
    showToast("评分维度名称不能重复");
    return null;
  }
  if (!next.some((d) => d.weight > 0)) {
    showToast("至少要有一个维度的权重大于 0");
    return null;
  }
  const prev = dimsOf(pos.rubric);
  for (const d of next) {
    const old = prev.find((o) => o.key === d.key);
    if (!old || old.name === d.name) continue;
    if (!pos.candidates.some((c) => isRated(dimScore(c.scores, d.key).score))) continue;
    const keep = await confirmDanger(
      `「${old.name}」改为「${d.name}」：已有评分要沿用到新名称吗？\n只是换个叫法选「确定」；考察内容变了选「取消」，该维度会重新待评。`
    );
    if (!keep) d.key = newDimension().key;
  }
  return next;
}

async function handleSaveRubric() {
  const pos = currentPos.value;
  if (!pos) return;
  const nextDims = await confirmDimensions(pos);
  if (!nextDims || currentPos.value?.id !== pos.id) return;
  pos.rubric.dimensions = nextDims;
  dimsDraft.value = nextDims.map((d) => ({ ...d }));
  currentPos.value.rubric.custom_questions = rubricQuestionsText.value
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
  currentPos.value.veto_rules = vetoRulesText.value
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
  currentPos.value.anti_fraud_buzzwords = antiFraudText.value
    .split(/[、,，\n]/)
    .map((s) => s.trim())
    .filter(Boolean);
  currentPos.value.title = currentPos.value.rubric.role_title.trim() || currentPos.value.title;
  await persistAllPositions();
  showToast(`已保存岗位标准（含红线与防雷栏）：${currentPos.value.title}`);
}

async function handleCreateCandidate() {
  const pos = currentPos.value;
  if (!pos) return;
  try {
    const added = await createCandidateInPosition(
      pos.id,
      newCandName.value,
      newCandAge.value,
      newCandSlot.value,
      newCandMode.value
    );
    pos.expanded = true;
    pos.candidates.unshift(added);
    selectedPosId.value = pos.id;
    selectedId.value = added.id;
    activeTab.value = "cockpit";
    newCandModalOpen.value = false;
    newCandName.value = "";
    newCandAge.value = "";
    newCandSlot.value = "";
    showToast(`已在「${pos.title}」新建候选人：${added.name}`);
  } catch (e) {
    showToast(`新建失败：${String(e)}`);
  }
}

/** 校验导入的 Rubric JSON：缺少必要字段返回 null，其余缺失或类型不对的字段补空 */
function normalizeRubric(raw: unknown): Rubric | null {
  if (!raw || typeof raw !== "object") return null;
  const r = raw as Record<string, unknown>;
  const text = (v: unknown) => (typeof v === "string" ? v.trim() : "");
  if (!text(r.role_title) || !Array.isArray(r.custom_questions)) return null;
  return {
    role_title: text(r.role_title),
    core_goal: text(r.core_goal),
    key_traits: text(r.key_traits),
    pragmatic_bar: text(r.pragmatic_bar),
    custom_questions: r.custom_questions.map(text).filter(Boolean),
    extra_notes: text(r.extra_notes),
    dimensions: normalizeDimensions(r.dimensions),
  };
}

async function handlePickJdFile() {
  const pos = currentPos.value;
  try {
    const res = await pickJdFile();
    if (!res) return;
    if (res.path.toLowerCase().endsWith(".json") && pos) {
      const parsed = normalizeRubric(JSON.parse(res.text));
      if (parsed) {
        pos.rubric = keepDimensionKeys(parsed, pos.rubric);
        pos.title = parsed.role_title;
        if (currentPos.value?.id === pos.id) syncPosFormTexts(pos);
        await persistAllPositions();
        showToast("已导入 Rubric JSON 配置并保存");
        return;
      }
    }
    jdPasteText.value = res.text;
    jdPdfPath.value = res.path.toLowerCase().endsWith(".pdf") ? res.path : null;
    showToast(
      res.text.trim()
        ? `已读取岗位文件，点击「AI 自动拆解」即可生成标准`
        : `已选择 PDF 扫描件，点击「AI 自动拆解」将调用 agy 视觉识别`
    );
  } catch (e) {
    showToast(`读取岗位文件失败：${String(e)}`);
  }
}

async function handleParseJd() {
  const pos = currentPos.value;
  if (!config.value || !pos || parsingJd.value) return;
  parsingJd.value = true;
  try {
    if (config.value.jj_enabled && config.value.jj_api_key && jdPasteText.value.trim()) {
      try {
        const res = await jjJdParse(config.value, pos.title, jdPasteText.value);
        pos.rubric = keepDimensionKeys(res.rubric, pos.rubric);
        pos.title = res.rubric.role_title;
        pos.veto_rules = res.veto_rules;
        pos.jj_profile_json = res.jj_profile_json;
        if (currentPos.value?.id === pos.id) syncPosFormTexts(pos);
        await persistAllPositions();
        showToast(`jj-core 已解析 v2 岗位画像（含 ${res.veto_rules.length} 条红线必核项）`);
        return;
      } catch (jjErr) {
        showToast(`jj-core 拆解回退本地引擎：${String(jjErr)}`);
      }
    }
    const parsed = await parseJdToRubric(config.value, jdPasteText.value, jdPdfPath.value);
    pos.rubric = keepDimensionKeys(parsed, pos.rubric);
    pos.title = parsed.role_title;
    if (currentPos.value?.id === pos.id) syncPosFormTexts(pos);
    await persistAllPositions();
    showToast(`已自动拆解并更新岗位标准：${parsed.role_title}`);
  } catch (e) {
    showToast(`拆解 JD 失败：${String(e)}`);
  } finally {
    parsingJd.value = false;
  }
}

async function handleExportCandidate(format: ExportFormat) {
  if (!currentCand.value || !rubric.value || exportingFmt.value) return;
  exportingFmt.value = format;
  try {
    const saved = await exportCandidateWithFormat(currentCand.value, rubric.value, format);
    if (saved) showToast(`已导出 ${format.toUpperCase()}：${saved}`);
  } catch (e) {
    showToast(`导出 ${format.toUpperCase()} 失败：${String(e)}`);
  } finally {
    exportingFmt.value = "";
  }
}

async function handleExportPosition(format: ExportFormat) {
  if (!currentPos.value || exportingFmt.value) return;
  exportingFmt.value = format;
  try {
    const saved = await exportPositionWithFormat(currentPos.value, format);
    if (saved) showToast(`已导出岗位总榜 ${format.toUpperCase()}：${saved}`);
  } catch (e) {
    showToast(`导出岗位总榜失败：${String(e)}`);
  } finally {
    exportingFmt.value = "";
  }
}

async function handleExportResults(round: RoundKey | "", format: ExportFormat) {
  if (!currentPos.value || exportingFmt.value) return;
  exportingFmt.value = format;
  try {
    const saved = await exportPositionResults(currentPos.value, round, format);
    if (saved) showToast(`已导出${round ? ROUND_LABELS[round] : "全部轮次"}面试结果 ${format.toUpperCase()}：${saved}`);
  } catch (e) {
    showToast(`导出面试结果失败：${String(e)}`);
  } finally {
    exportingFmt.value = "";
  }
}

/** 从岗位结果表打开某位候选人的某一轮 */
async function openRoundResult(c: Candidate, key: RoundKey) {
  selectedId.value = c.id;
  activeTab.value = "cockpit";
  await nextTick();
  viewRound.value = key === currentRound(c) ? "" : key;
  cockpitTab.value = "result";
}

async function runCheckAgyAuth() {
  if (!config.value) return;
  testResult.value = "正在检测 AGY CLI 登录态…";
  try {
    const msg = await checkAgyAuth(config.value);
    testResult.value = `AGY 登录态：${msg}`;
    showToast("AGY 登录态正常");
  } catch (e) {
    testResult.value = String(e);
    showToast("AGY 未登录或检测失败");
  }
}

async function clearCurrentUtterances() {
  if (!currentCand.value) return;
  currentCand.value.utterances = [];
  // 前面轮次带过来的存疑不属于本轮对话，保留
  currentCand.value.signals = currentCand.value.signals.filter((x) => x.from_round);
  currentCand.value.progress_summary = "";
  await persistAllPositions();
  showToast("已清空当前候选人的对话记录");
}

function setDimScore(c: Candidate, key: string, value: string) {
  c.scores[key] = { ...dimScore(c.scores, key), score: Number(value) };
}

async function persistScoreEdit() {
  if (currentCand.value) {
    currentCand.value.score_source = "手动微调";
  }
  await persistAllPositions();
}

function importFailedNote(failed: string[]) {
  return failed.length ? `另有 ${failed.length} 份未导入：${failed.join("；")}` : "";
}

async function importResumePathsIntoPosition(pos: Position, filePaths: string[]) {
  const { added: addedList, failed } = await importResumesFromPaths(pos.id, filePaths);
  if (!addedList.length) return;
  pos.expanded = true;
  for (const added of addedList) {
    pos.candidates.unshift(added);
  }
  selectCandidateNode(pos, addedList[0]);
  showToast(`已导入 ${addedList.length} 份简历到「${pos.title}」，正在后台逐份 AI 解析…${importFailedNote(failed)}`, failed.length ? 12000 : undefined);
  void (async () => {
    for (const item of addedList) {
      const liveCand = pos.candidates.find((c) => c.id === item.id);
      if (liveCand) {
        await parseCandidateInPosition(pos, liveCand, addedList.length > 1);
      }
    }
    if (addedList.length > 1) {
      showToast(`已完成 ${addedList.length} 份简历的批量 AI 解析`);
    }
  })();
}

async function handleUploadAudio() {
  const pos = currentPos.value;
  const cand = currentCand.value;
  if (!pos || !cand || uploadingAudio.value) return;
  uploadingAudio.value = true;
  try {
    const saved = await pickAndImportAudioForCandidate(pos.id, cand.id);
    if (saved) {
      cand.last_audio_path = saved;
      await persistAllPositions();
      showToast(`录音已上传归档，可在「面试结果」里点「重听重构对话」进行原声精听`);
    }
  } catch (e) {
    showToast(`上传录音失败：${String(e)}`);
  } finally {
    uploadingAudio.value = false;
  }
}

function findDropPositionIdAt(x: number, y: number): string {
  const el = document.elementFromPoint(x, y) as HTMLElement | null;
  const node = el?.closest("[data-drop-pos-id]") as HTMLElement | null;
  return node?.dataset.dropPosId ?? "";
}

async function handleNativeDrop(paths: string[], x: number, y: number) {
  dragOverWindow.value = false;
  const hitPosId = findDropPositionIdAt(x, y);
  dragHoverPosId.value = "";
  if (!paths.length) return;

  // 导入简历会切换选中项，先记住拖放时的录音归属
  const audioPos = currentPos.value;
  const audioCand = currentCand.value;

  const resumes = paths.filter(isResumeFile);
  const audios = paths.filter((p) =>
    /\.(mp3|m4a|wav|aac|ogg|flac|mp4|webm)$/i.test(p)
  );

  if (resumes.length) {
    const targetPos =
      positions.value.find((p) => p.id === hitPosId) ?? currentPos.value;
    if (targetPos) {
      try {
        await importResumePathsIntoPosition(targetPos, resumes);
      } catch (e) {
        showToast(`拖入简历导入失败：${String(e)}`);
      }
    }
  }

  if (audios.length && audioPos && audioCand) {
    uploadingAudio.value = true;
    try {
      const saved = await importAudioFromPath(
        audioPos.id,
        audioCand.id,
        audios[0]
      );
      audioCand.last_audio_path = saved;
      await persistAllPositions();
      showToast(`已拖入录音并关联至「${audioCand.name}」，可在「面试结果」里点「重听重构对话」`);
    } catch (e) {
      showToast(`拖入录音失败：${String(e)}`);
    } finally {
      uploadingAudio.value = false;
    }
  } else if (!resumes.length && !audios.length) {
    showToast("请拖入简历（PDF / Word / Markdown）或音频文件（mp3 / m4a / wav）");
  }
}

async function handleImportPdf(targetPos?: Position) {
  const pos = targetPos ?? currentPos.value;
  if (!pos) return;
  try {
    const { added: addedList, failed } = await pickAndImportResumesToPosition(pos.id);
    if (addedList.length) {
      pos.expanded = true;
      for (const added of addedList) {
        pos.candidates.unshift(added);
      }
      selectCandidateNode(pos, addedList[0]);
      showToast(`已导入 ${addedList.length} 份简历，正在后台逐份 AI 解析…${importFailedNote(failed)}`, failed.length ? 12000 : undefined);
      // 后台顺序解析每一份上传的简历，左侧树实时显示「解析中…」状态
      void (async () => {
        for (const item of addedList) {
          const liveCand = pos.candidates.find((c) => c.id === item.id);
          if (liveCand) {
            await parseCandidateInPosition(pos, liveCand, addedList.length > 1);
          }
        }
        if (addedList.length > 1) {
          showToast(`已完成 ${addedList.length} 份简历的批量 AI 解析`);
        }
      })();
    }
  } catch (e) {
    showToast(`导入失败：${String(e)}`);
  }
}

async function deleteCandidateNode(pos: Position, cand: Candidate) {
  if (listening.value && cand.id === sessionCandId.value) {
    showToast("正在为该候选人收听，请先停止收听再删除");
    return;
  }
  if (!(await confirmDanger(`确定从「${pos.title}」中删除简历/候选人「${cand.name}」吗？`))) {
    return;
  }
  const idx = pos.candidates.findIndex((c) => c.id === cand.id);
  if (idx !== -1) {
    pos.candidates.splice(idx, 1);
    if (selectedId.value === cand.id) {
      selectedId.value = pos.candidates[0]?.id ?? "";
    }
    await persistAllPositions();
    showToast(`已删除简历：${cand.name}`);
  }
}

async function deleteCurrentCandidate() {
  if (!currentPos.value || !currentCand.value) return;
  await deleteCandidateNode(currentPos.value, currentCand.value);
}

async function markAsked() {
  if (!activeQuestion.value || !currentCand.value) return;
  activeQuestion.value.asked = true;
  if (!currentCand.value.asked_questions) currentCand.value.asked_questions = [];
  if (!currentCand.value.asked_questions.includes(activeQuestion.value.question)) {
    currentCand.value.asked_questions.push(activeQuestion.value.question);
  }
  // 若该题本身来自岗位母题，自动标记母题已覆盖
  if (
    rubric.value?.custom_questions.includes(activeQuestion.value.question) &&
    !(currentCand.value.covered_rubric_questions ?? []).includes(activeQuestion.value.question)
  ) {
    if (!currentCand.value.covered_rubric_questions) {
      currentCand.value.covered_rubric_questions = [];
    }
    currentCand.value.covered_rubric_questions.push(activeQuestion.value.question);
  }
  await persistAllPositions();
}

async function toggleRole(uttId: string) {
  if (!currentCand.value) return;
  const u = currentCand.value.utterances.find((x) => x.id === uttId);
  if (u) {
    u.role = u.role === "interviewer" ? "candidate" : "interviewer";
    await persistAllPositions();
  }
}

async function swapAllRoles() {
  if (!currentCand.value) return;
  for (const u of currentCand.value.utterances) {
    u.role = u.role === "interviewer" ? "candidate" : "interviewer";
  }
  await persistAllPositions();
  showToast("已互换整场面试官与候选人角色标签");
}

async function appendManualUtterance() {
  if (!currentCand.value || !newNoteText.value.trim()) return;
  const now = new Date().toTimeString().slice(0, 8);
  currentCand.value.utterances.push({
    id: `u-${Date.now()}`,
    role: "candidate",
    text: newNoteText.value.trim(),
    ts: now,
  });
  newNoteText.value = "";
  await persistAllPositions();
  scrollTranscriptToBottom();
}

/** 启动时静默检查，失败不打扰；手动检查时给出结果 */
async function runUpdateCheck(manual: boolean) {
  if (checkingUpdate.value || updateProgress.value >= 0) return;
  checkingUpdate.value = true;
  try {
    updateInfo.value = await checkUpdate();
    updateError.value = "";
    if (updateInfo.value) updateModalOpen.value = true;
    else if (manual) showToast(`当前 v${APP_VERSION} 已是最新版本`);
  } catch (e) {
    if (manual) showToast(String(e));
  } finally {
    checkingUpdate.value = false;
  }
}

async function runUpdateInstall() {
  updateError.value = "";
  updateProgress.value = 0;
  try {
    await installUpdate((p) => {
      updateProgress.value = p;
    });
  } catch (e) {
    updateError.value = String(e);
    updateProgress.value = -1;
  }
}

async function copyReport(text: string) {
  await navigator.clipboard?.writeText(text).catch(() => {});
  showToast("终评报告已复制到剪贴板");
}

onMounted(async () => {
  const [cfg, posList, clis, vps, devs] = await Promise.all([
    loadConfig(),
    loadPositions().catch((e) => {
      storageError.value = String(e);
      return null;
    }),
    detectLocalClis().catch(() => []),
    vpList().catch((e) => {
      storageNotice.value = String(e);
      return [];
    }),
    listAudioInputDevices(false).catch(() => []),
  ]);
  config.value = cfg;
  applyTheme(cfg.theme);
  if (posList) {
    positions.value = posList;
    positionsLoaded.value = true;
    if (posList[0]) selectPosition(posList[0]);
  }
  const notices = await takeStorageNotices().catch(() => []);
  if (notices.length) storageNotice.value = [storageNotice.value, ...notices].filter(Boolean).join("；");
  cliTools.value = clis;
  voiceprints.value = vps;
  audioDevices.value = devs;
  void runUpdateCheck(false);

  unlisteners = await subscribeAsrEvents({
    onPartial: (p) => {
      livePartialText.value = p.text;
      asrError.value = "";
    },
    onFinal: async (p) => {
      livePartialText.value = "";
      asrError.value = "";
      // 按事件自带的候选人归档，不能用当前选中项
      const cand = findCandidate(p.candidate_id);
      if (!cand || !p.text.trim()) return;
      let note: string | null = null;
      if (p.source === "dual_track") note = "双轨";
      else if (p.source === "voiceprint") {
        note = p.speaker_label
          ? `声纹 · ${p.speaker_label} ${p.similarity.toFixed(2)}`
          : `非面试官 ${p.similarity.toFixed(2)}`;
      } else if (p.source === "semantic") note = "语义智能判定";
      else if (p.source === "cluster") note = `聚类 ${p.similarity.toFixed(2)}`;
      else if (p.source === "fallback") note = "声音过短，默认候选人";
      const nextRole = p.role === "interviewer" ? "interviewer" : "candidate";
      const cleanText = p.text.trim();
      const list = roundTarget(cand, sessionRound).utterances;
      const prev = list[list.length - 1];
      // 自动合并同一说话人 8 秒内的连续碎句（总长 <= 180 字），避免实录碎成一屏
      let merged = false;
      if (prev && prev.role === nextRole && prev.text.length + cleanText.length <= 180) {
        const parseSec = (t: string) => {
          const parts = t.split(":").map(Number);
          return parts.length === 3 ? parts[0] * 3600 + parts[1] * 60 + parts[2] : -999;
        };
        const gap = Math.abs(parseSec(p.ts) - parseSec(prev.ts));
        if (gap <= 8) {
          const sep = /[。！？!?，,；;]$/.test(prev.text) ? "" : "，";
          prev.text = `${prev.text}${sep}${cleanText}`;
          prev.ts = p.ts;
          if (note) prev.audio_note = note;
          merged = true;
        }
      }
      if (!merged) {
        list.push({
          id: `u-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
          role: nextRole,
          text: cleanText,
          ts: p.ts,
          audio_note: note,
        });
      }
      // 保存失败会常驻提示，不能因此中断转写和分析
      await persistAllPositions().catch(() => {});
      if (cand.id === currentCand.value?.id) scrollTranscriptToBottom();
      // 收到新实录时，若开启自动分析且距上次分析已满间隔（或本场首次），立即触发实时分析
      if (listening.value && cand.id === sessionCandId.value && autoAnalyze.value && !analyzing.value && config.value) {
        const minGapMs = Math.max(8, config.value.auto_analyze_interval_sec) * 1000;
        if (lastAnalyzeAt.value === 0 || Date.now() - lastAnalyzeAt.value >= minGapMs) {
          void runLiveAnalysis(true, cand);
        }
      }
    },
    onStatus: (p) => {
      asrStatusMsg.value = p.message;
    },
    onSystemAudioSilent: (silent) => {
      systemAudioSilent.value = silent;
    },
    onAudioSlice: async (p) => {
      for (const pos of positions.value) {
        const owner = pos.candidates.find((c) => c.id === p.candidate_id);
        if (!owner) continue;
        // 停止收听后才返回的切片，若已进入下一轮则写回原来那一轮
        const target = owner.id === sessionCandId.value ? roundTarget(owner, sessionRound) : owner;
        let patchedCount = 0;
        let backfilledCount = 0;

        // 1. 将 Track B 词/句级纠错直接回写到最近 30 条实时对话实录
        const corrs = p.corrections ?? [];
        if (corrs.length && target.utterances.length) {
          const startIdx = Math.max(0, target.utterances.length - 30);
          for (let i = startIdx; i < target.utterances.length; i++) {
            const u = target.utterances[i];
            let changed = false;
            for (const c of corrs) {
              if (c.asr && c.actual && u.text.includes(c.asr)) {
                u.text = u.text.split(c.asr).join(c.actual);
                changed = true;
              }
            }
            if (changed) {
              u.audio_note = "已原声纠错";
              patchedCount += 1;
            }
          }
        }

        // 2. 若本时间窗原本 ASR 漏录/出字极少，把原声听出的清晰轮次补录进实时对话实录
        const turns = p.cleaned_turns ?? [];
        if (turns.length && (target.utterances.length === 0 || (patchedCount === 0 && target.utterances.length < 2))) {
          const nowTs = new Date().toTimeString().slice(0, 8);
          for (const t of turns) {
            target.utterances.push({
              id: `u-tb-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
              role: t.role === "interviewer" ? "interviewer" : "candidate",
              text: t.text,
              ts: nowTs,
              audio_note: p.time_range ? `原声校对 ${p.time_range}` : "原声校对",
            });
            backfilledCount += 1;
          }
        }

        if (p.signals.length) {
          target.signals = mergeSignals(p.signals, target.signals, 24);
        }
        await persistAllPositions();
        if (owner.id === currentCand.value?.id) {
          scrollTranscriptToBottom();
        }
        const summaryParts: string[] = [];
        if (patchedCount > 0) summaryParts.push(`已就地纠错 ${patchedCount} 句`);
        if (backfilledCount > 0) summaryParts.push(`原声补录 ${backfilledCount} 句`);
        if (p.signals.length > 0) summaryParts.push(`雷达 +${p.signals.length}`);
        if (summaryParts.length) {
          showToast(`第 ${p.chunk_index} 段原声复核完成：${summaryParts.join(" · ")}`);
        }

        // 3. 若有纠错或补录落地，立即回灌触发一次实时分析（更新追问与各维度评分）
        if (
          (patchedCount > 0 || backfilledCount > 0) &&
          target === owner &&
          autoAnalyze.value &&
          !analyzing.value
        ) {
          void runLiveAnalysis(true, owner);
        }
        break;
      }
    },
    onError: (msg) => {
      asrError.value = msg;
      showToast(msg);
    },
  });

  const unDrop = await subscribeNativeFileDrop({
    onHover: (x, y) => {
      dragOverWindow.value = true;
      dragHoverPosId.value = findDropPositionIdAt(x, y);
    },
    onDrop: (paths, x, y) => {
      void handleNativeDrop(paths, x, y);
    },
    onLeave: () => {
      dragOverWindow.value = false;
      dragHoverPosId.value = "";
    },
  });
  if (unDrop) unlisteners.push(unDrop);
  window.addEventListener("keydown", onGlobalKeydown);
});

onBeforeUnmount(() => {
  window.removeEventListener("keydown", onGlobalKeydown);
  if (listening.value) stopListening();
  unlisteners.forEach((fn) => fn());
});
</script>

<template>
  <!-- 伴随浮窗模式（HUD） -->
  <div v-if="hudMode" class="hud-shell">
    <div class="hud-top">
      <span class="hud-name">{{ currentCand?.name ?? "未选择" }}<template v-if="currentCand"> · {{ ROUND_LABELS[currentRound(currentCand)] }}</template></span>
      <div class="hud-top-right">
        <span class="live-pill" :class="{ active: listening }" @click="toggleListening">
          <span class="live-dot"></span><span class="num">{{ !listening ? "收听" : listeningHere ? elapsedLabel : `${sessionCand?.name ?? "其他人"} ${elapsedLabel}` }}</span>
        </span>
        <button class="btn-mini" @click="toggleHud">展开</button>
      </div>
    </div>

    <div v-if="systemAudioSilent && listening" class="auto-err-bar">{{ SYSTEM_AUDIO_HINT }}</div>

    <DoubtBar
      v-if="currentCand"
      compact
      :signals="currentCand.signals"
      :candidate-id="currentCand.id"
      @ask="askDoubt"
      @resolve="handleResolveDoubt"
    />

    <div v-if="activeQuestion" class="hud-card">
      <div class="eyebrow">
        <span v-if="activeQuestion.kind === 'deep_dive'" class="q-kind-tag deep">深挖</span>
        <span v-else-if="activeQuestion.kind === 'blindspot'" class="q-kind-tag blind">补盲</span>
        {{ activeQuestion.category }}
      </div>
      <div class="hud-q">「{{ activeQuestion.question }}」</div>
      <div class="muted-sm">测：{{ activeQuestion.why }}</div>
      <div v-if="activeQuestion.watch_for" class="watch-for-line">{{ activeQuestion.watch_for }}</div>
      <div class="hud-actions">
        <button class="btn-primary-sm" @click="markAsked">已问 · 下一条</button>
        <button class="btn-mini" :disabled="analyzing" @click="runLiveAnalysis()">
          {{ analyzing ? "分析中…" : "立即追问" }}
        </button>
      </div>
    </div>

    <div class="hud-sub">
      <template v-if="partialText">
        <b>识别中：</b>{{ partialText }}
      </template>
      <template v-else-if="currentCand?.utterances.length">
        <b>{{ currentCand.utterances[currentCand.utterances.length - 1].role === "interviewer" ? "面试官" : currentCand.name }}：</b>
        {{ currentCand.utterances[currentCand.utterances.length - 1].text }}
      </template>
      <template v-else>点击右上角「收听」开始实时转写…</template>
    </div>
  </div>

  <!-- 完整工作台模式 -->
  <div v-else class="desktop-shell">
    <!-- 左侧极简边栏 -->
    <aside class="sidebar">
      <div class="brand-row">
        <span class="brand-left">
          <svg class="brand-logo" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2"/><line x1="12" y1="19" x2="12" y2="22"/></svg>
          <span class="brand-title">Interview Copilot</span>
        </span>
        <button v-if="updateInfo" class="btn-tiny" :title="`当前 v${APP_VERSION}`" @click="updateModalOpen = true">升级 v{{ updateInfo.version }}</button>
        <span v-else class="brand-ver">v{{ APP_VERSION }}</span>
      </div>

      <div class="tree-head">
        <span class="nav-group-label" style="padding:0;">岗位树 ({{ positions.length }})</span>
        <button class="btn-tiny" @click="newPosModalOpen = true">+ 新建岗位</button>
      </div>
      <div class="search-wrap">
        <svg class="ic-muted" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>
        <input ref="searchInputRef" v-model="searchQuery" class="side-search-in" placeholder="搜索候选人 (⌘K)…" />
      </div>

      <div class="tree-list">
        <div
          v-for="pos in positions"
          :key="pos.id"
          class="tree-node"
          :class="{ 'drop-target': dragHoverPosId === pos.id }"
          :data-drop-pos-id="pos.id"
        >
          <div
            class="tree-pos-row"
            :class="{ active: currentPos?.id === pos.id }"
            @click="selectPosition(pos)"
          >
            <button class="tree-toggle" @click.stop="togglePositionExpand(pos)">
              {{ pos.expanded ? "▾" : "▸" }}
            </button>
            <svg class="ic-tree" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect width="20" height="14" x="2" y="7" rx="2"/><path d="M16 21V5a2 2 0 0 0-2-2h-4a2 2 0 0 0-2 2v16"/></svg>
            <span class="truncate tree-pos-title" :title="pos.title">{{ pos.title }}</span>
            <span v-if="pos.jj_profile_json" class="v2-badge" title="已绑定 jj-core v2 岗位画像">v2</span>
            <span class="tree-pos-actions">
              <button class="tree-icon" title="批量上传简历到此岗位（PDF / Word / Markdown）" @click.stop="handleImportPdf(pos)">+</button>
              <button class="tree-icon" title="编辑此岗位标准 Rubric / JD" @click.stop="selectPosition(pos, true)">标准</button>
              <button v-if="positions.length > 1" class="tree-icon danger" title="删除此岗位" @click.stop="deletePositionNode(pos)">×</button>
            </span>
          </div>

          <div v-if="pos.expanded" class="tree-children">
            <div v-if="!filteredForPos(pos).length" class="tree-empty">
              可将 PDF / Word / Markdown 简历直接拖入此岗位
            </div>
            <div
              v-for="c in filteredForPos(pos)"
              :key="c.id"
              class="tree-child"
              :class="{ active: activeTab === 'cockpit' && currentPos?.id === pos.id && currentCand?.id === c.id }"
              @click="selectCandidateNode(pos, c)"
            >
              <span class="tree-child-name">
                <svg class="ic-file" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14.5 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7.5L14.5 2z"/><polyline points="14 2 14 8 20 8"/></svg>
                <span class="truncate">{{ c.name }}</span>
              </span>
              <span class="tree-child-right">
                <span v-if="parsingCandIds.includes(c.id)" class="tier-pill parsing">解析中…</span>
                <span v-else-if="failedCandIds.includes(c.id)" class="tier-pill err">解析失败</span>
                <span v-else class="tier-pill num" :class="{ pending: c.tier === '待解析' || c.tier === '待评估' }">{{ c.tier }}</span>
                <span class="tree-child-ops">
                  <button class="tree-icon" title="查看简历" @click.stop="openResumeFor(pos, c)">看</button>
                  <button class="tree-icon" title="编辑信息/移动岗位" @click.stop="openEditFor(pos, c)">改</button>
                  <button class="tree-icon danger" title="删除此简历" @click.stop="deleteCandidateNode(pos, c)">×</button>
                </span>
              </span>
              <span class="rf-tree-flow">
                <span class="rf-pips">
                  <i
                    v-for="cell in roundCells(c, listening && sessionCandId === c.id, dimsOf(pos.rubric))"
                    :key="cell.key"
                    :class="[cell.state, cell.conclusion]"
                    :title="`${cell.label}：${cell.text}`"
                  >{{ cell.label[0] }}</i>
                </span>
                <span v-if="openDoubts(c.signals).length" class="rf-tree-doubt num" :title="`${openDoubts(c.signals).length} 条存疑待核实`">存疑 {{ openDoubts(c.signals).length }}</span>
              </span>
            </div>
          </div>
        </div>
      </div>

      <div class="nav-group-label" style="margin-top: 8px;">工作区</div>
      <div class="nav-item" :class="{ active: activeTab === 'leaderboard' }" @click="activeTab = 'leaderboard'">
        <span class="nav-left">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3v18h18"/><path d="M18 17V9"/><path d="M13 17V5"/><path d="M8 17v-3"/></svg>
          <span>当前岗位总榜</span>
        </span>
        <span class="cli-count num">{{ candidates.length }}</span>
      </div>
      <div class="nav-item" :class="{ active: activeTab === 'rubric' }" @click="activeTab = 'rubric'">
        <span class="nav-left">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/><rect width="8" height="4" x="8" y="2" rx="1"/><path d="M9 12h6"/><path d="M9 16h6"/></svg>
          <span>岗位列表 / JD</span>
        </span>
        <span class="cli-count num">{{ positions.length }}</span>
      </div>
      <div class="nav-item" :class="{ active: activeTab === 'settings' }" @click="activeTab = 'settings'">
        <span class="nav-left">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z"/></svg>
          <span>全局设置</span>
        </span>
        <span class="cli-count num">{{ cliTools.filter((t) => t.available && t.category === "ai_cli").length }}</span>
      </div>

      <!-- 极简一行底栏（声纹状态胶囊 + 3 个精致图标按钮） -->
      <div class="sidebar-dock">
        <button
          class="dock-vp"
          :class="{ on: usableVoiceprints.length > 0 }"
          :title="outdatedVoiceprints.length ? `${outdatedVoiceprints.length} 个面试官声纹需要重新录入，点击处理` : voiceprints.length ? `已录 ${voiceprints.length} 个面试官声纹，点击管理/录入` : '点击管理或录入面试官声纹（含姓名与试音词）'"
          @click="vpModalOpen = true"
        >
          <i class="status-dot" :class="{ on: usableVoiceprints.length > 0 }"></i>
          <span>{{ enrollingRemain > 0 ? `录音 ${enrollingRemain}s` : outdatedVoiceprints.length ? "声纹需重录" : voiceprints.length ? `声纹(${voiceprints.length})` : "声纹管理" }}</span>
        </button>

        <div class="dock-icons">
          <button class="dock-btn" title="新建空白候选人" @click="newCandModalOpen = true">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><line x1="19" y1="8" x2="19" y2="14"/><line x1="22" y1="11" x2="16" y2="11"/></svg>
          </button>
          <button class="dock-btn" title="切换伴随浮窗模式（置顶不遮挡会议）" @click="toggleHud">
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2"/><rect width="7" height="10" x="12" y="7" rx="1"/></svg>
          </button>
          <button class="dock-btn" :title="config?.theme === 'dark' ? '切换浅色模式' : '切换深色模式'" @click="toggleTheme">
            <svg v-if="config?.theme === 'dark'" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/></svg>
            <svg v-else width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>
          </button>
        </div>
      </div>
    </aside>

    <!-- 右侧主内容 -->
    <div class="main-wrap">
      <!-- 视图 1：面试驾驶舱 -->
      <template v-if="activeTab === 'cockpit' && currentCand">
        <header class="topbar">
          <div style="min-width:0;display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
            <span class="top-name">{{ currentCand.name }}</span>
            <span class="top-meta">{{ currentCand.role_tag }} · {{ currentCand.slot }}</span>
            <button
              class="jj-status-pill"
              :class="{ on: jjReady }"
              :title="jjReady ? 'jj-core 增强引擎已启用，点击查看配置与 6 项能力状态' : '当前使用本地离线引擎，点击前往配置 jj-core'"
              @click="openJjSettings"
            >
              <i class="status-dot" :class="{ on: jjReady }"></i>
              <span>{{ jjReady ? "jj-core 已启用" : "本地引擎" }}</span>
            </button>
          </div>
          <div class="top-right">
            <div class="mode-seg" title="选择谈话人识别模式">
              <button :class="{ active: audioMode === 'single' }" :disabled="listening" @click="audioMode = 'single'">单麦声纹</button>
              <button :class="{ active: audioMode === 'dual' }" :disabled="listening" @click="audioMode = 'dual'">线上双轨</button>
            </div>
            <button class="btn-icon-text" title="选择拾音麦克风与耳机/虚拟声卡路由" :disabled="listening" @click="refreshAudioDevices(true); audioDeviceModalOpen = true">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M3 14h3a2 2 0 0 1 2 2v3a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-7a9 9 0 0 1 18 0v7a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3"/></svg>
              <span>设备</span>
            </button>
            <button class="btn-mini" title="开场前 5 秒麦克风试音 + 百炼实时 ASR 连通性自检" :disabled="listening" @click="openListenTest">
              试音测试
            </button>
            <div v-if="listening" class="meter" title="实时麦克风音量">
              <i :style="{ width: `${audioLevel}%` }"></i>
            </div>
            <span class="live-pill" :class="{ active: listening }" @click="toggleListening">
              <span class="live-dot"></span>
              <span class="num">{{ !listening ? "开始收听" : listeningHere ? `停止 ${elapsedLabel}` : `停止「${sessionCand?.name ?? "其他人"}」${elapsedLabel}` }}</span>
            </span>
            <button class="btn-primary-sm" :disabled="analyzing" @click="runLiveAnalysis()">
              {{ analyzing ? "分析中…" : "立即追问" }}
            </button>
            <button class="btn-mini" :disabled="generatingReport" @click="runGenerateReport">
              {{ generatingReport ? "生成中…" : "终评" }}
            </button>
            <button v-if="config?.jj_enabled" class="btn-mini" title="jj-core V3 知识库实时查证" @click="openKbLookup">
              知识库
            </button>
          </div>
        </header>

        <RoundStepper :cells="cells" :viewing="viewRound || currentRound(currentCand)" :elapsed="elapsedLabel" @select="handleRoundSelect" />

        <div class="rf-tabs">
          <div class="rf-tablist" role="tablist">
            <button v-if="!viewRound" role="tab" :aria-selected="cockpitTab === 'live'" :class="{ on: cockpitTab === 'live' }" @click="cockpitTab = 'live'">面试过程</button>
            <button role="tab" :aria-selected="cockpitTab === 'result'" :class="{ on: cockpitTab === 'result' }" @click="cockpitTab = 'result'">
              {{ ROUND_LABELS[viewRound || currentRound(currentCand)] }}结果
            </button>
          </div>
          <ExportBar
            label="导出报告"
            :busy="exportingFmt"
            title="导出这位候选人的完整评估报告，包含已进行的所有轮次"
            @export="handleExportCandidate"
          />
          <div class="rf-tab-acts">
            <template v-if="viewRound">
              <span class="rf-dim">{{ ROUND_LABELS[viewRound] }}已归档</span>
              <button class="rf-btn" @click="showLiveRound(hasRecord(currentCand) && !listeningHere ? 'result' : 'live')">回到{{ ROUND_LABELS[currentRound(currentCand)] }}</button>
            </template>
            <template v-else>
              <label v-if="relabelOptions(currentCand).length > 1 && !listeningHere" class="rf-dim">
                本轮是
                <select :value="currentRound(currentCand)" @change="relabelRound(($event.target as HTMLSelectElement).value as RoundKey)">
                  <option v-for="k in relabelOptions(currentCand)" :key="k" :value="k">{{ ROUND_LABELS[k] }}</option>
                </select>
              </label>
              <button v-if="!hasRecord(currentCand) && currentCand.rounds?.length && !listeningHere" class="rf-btn" @click="undoRoundStart">
                撤回到{{ ROUND_LABELS[currentCand.rounds[currentCand.rounds.length - 1].key] }}
              </button>
              <button v-if="hasRecord(currentCand) && !currentCand.round_finished && !listeningHere" class="rf-btn solid" @click="endCurrentRound">
                结束{{ ROUND_LABELS[currentRound(currentCand)] }}
              </button>
              <button v-if="currentCand.round_finished && nextRoundKey" class="rf-btn solid" @click="goToRound(nextRoundKey)">
                进入{{ ROUND_LABELS[nextRoundKey] }}
              </button>
            </template>
          </div>
        </div>

        <RoundResult
          v-if="cockpitTab === 'result' && resultView"
          :record="resultView.record"
          :round-key="resultView.key"
          :dimensions="resultView.dimensions"
          :conclusion="resultView.conclusion"
          :ended-at="resultView.endedAt"
          :candidate-name="currentCand.name"
          :archived="resultView.archived"
          :generating="generatingReport"
          :uploading="uploadingAudio"
          :calibrating="analyzingAudio"
          @conclude="setConclusion"
          @resolve="handleResolveDoubt"
          @report="runGenerateReport"
          @copy="copyReport"
          @upload="handleUploadAudio"
          @calibrate="runAudioCalibration"
        />

        <div v-else class="cockpit-grid">
          <section class="doc-pane">
            <DoubtBar
              :signals="currentCand.signals"
              :candidate-id="currentCand.id"
              @ask="askDoubt"
              @resolve="handleResolveDoubt"
            />
            <!-- 上部可折叠卡片区（速查手卡 + 焦点追问） -->
            <div class="doc-top-cards">
              <!-- 速查手卡（支持一键折叠，把空间让给实时语音区） -->
              <div class="cheat-strip" :class="{ collapsed: cheatCollapsed }">
                <div class="cheat-head">
                  <div class="cheat-title">
                    <button class="collapse-btn" :title="cheatCollapsed ? '展开简历速查手卡' : '折叠简历速查手卡'" @click="cheatCollapsed = !cheatCollapsed">
                      {{ cheatCollapsed ? "▸" : "▾" }}
                    </button>
                    <span>简历速查手卡</span>
                    <span class="tier-pill num">{{ currentCand.tier }}</span>
                    <span v-if="analysisMeta" class="muted-xs num">上次分析：{{ analysisMeta }}</span>
                  </div>
                  <div class="cheat-actions">
                    <button class="btn-mini" @click="resumeModalOpen = true">查看简历</button>
                    <button class="btn-mini" :disabled="uploadingAudio" @click="handleUploadAudio">
                      {{ uploadingAudio ? "上传中…" : "上传录音" }}
                    </button>
                    <button class="btn-mini" @click="currentPos && openEditFor(currentPos, currentCand)">编辑</button>
                    <button class="btn-mini" :disabled="parsingResume" @click="runParseResumeAi">
                      {{ parsingResume ? "解析中…" : "AI 解析简历" }}
                    </button>
                    <button class="btn-mini" @click="deleteCurrentCandidate">删除</button>
                  </div>
                </div>
                <template v-if="!cheatCollapsed">
                  <p class="cheat-summary">{{ currentCand.summary }}</p>
                  <div v-if="currentCand.focus_points.length || (currentPos?.anti_fraud_buzzwords?.length)" class="cheat-focus-row">
                    <span v-for="(fp, fi) in currentCand.focus_points" :key="fi" class="focus-chip">{{ fp }}</span>
                    <span
                      v-for="(bw, bi) in currentPos?.anti_fraud_buzzwords ?? []"
                      :key="'bw-' + bi"
                      class="focus-chip warn-chip"
                      title="面试防雷包装词：听到时注意追问具体个人动作与数据"
                    >防雷：{{ bw }}</span>
                  </div>
                </template>
              </div>

              <!-- 焦点追问（支持一键折叠，折叠时保留主问题单行预览） -->
              <div v-if="activeQuestion" class="focus-card" :class="{ collapsed: focusCollapsed }">
                <div class="focus-head" :style="{ marginBottom: focusCollapsed ? '0' : '8px' }">
                  <span class="eyebrow" style="display:inline-flex;align-items:center;gap:6px;min-width:0;flex:1;">
                    <button class="collapse-btn" :title="focusCollapsed ? '展开焦点追问' : '折叠焦点追问'" @click="focusCollapsed = !focusCollapsed">
                      {{ focusCollapsed ? "▸" : "▾" }}
                    </button>
                    <span v-if="activeQuestion.kind === 'deep_dive'" class="q-kind-tag deep">顺着深挖</span>
                    <span v-else-if="activeQuestion.kind === 'blindspot'" class="q-kind-tag blind">补盲 / 转场</span>
                    <span style="flex-shrink:0;">{{ activeQuestion.category }}</span>
                    <span v-if="focusCollapsed" class="truncate focus-collapsed-preview">「{{ activeQuestion.question }}」</span>
                  </span>
                  <div style="display:flex;align-items:center;gap:10px;flex-shrink:0;">
                    <label class="auto-chk">
                      <input v-model="autoAnalyze" type="checkbox" />
                      自动 {{ config?.auto_analyze_interval_sec ?? 15 }}s
                    </label>
                    <button class="link-btn" @click="copyQuestionText(activeQuestion.question)">复制</button>
                    <button class="link-btn" @click="markAsked">已问 · 下一条 →</button>
                  </div>
                </div>
                <template v-if="!focusCollapsed">
                  <div class="focus-q">「{{ activeQuestion.question }}」</div>
                  <div class="muted-sm" style="margin-top: 6px;">测：{{ activeQuestion.why }}</div>
                  <div v-if="activeQuestion.watch_for" class="watch-for-line">
                    {{ activeQuestion.watch_for }}
                  </div>

                  <!-- 备选追问（刷新不覆盖当前正在念的题） -->
                  <div v-if="backupQuestions.length" class="backup-strip">
                    <span class="muted-xs" style="flex-shrink:0;">备选 ({{ backupQuestions.length }})：</span>
                    <button
                      v-for="(bq, bi) in backupQuestions.slice(0, 2)"
                      :key="bi"
                      class="backup-chip"
                      :title="bq.question"
                      @click="promoteBackupQuestion(bi)"
                    >
                      {{ bq.kind === "deep_dive" ? "[深挖] " : bq.kind === "blindspot" ? "[补盲] " : "" }}{{ bq.question }}
                    </button>
                  </div>

                  <!-- 母题覆盖率微条 -->
                  <div v-if="rubricCoverage.total > 0" class="rubric-bar">
                    <button class="link-btn" style="color:var(--text-2);" @click="showRubricChecklist = !showRubricChecklist">
                      岗位母题覆盖：{{ rubricCoverage.done }} / {{ rubricCoverage.total }} {{ showRubricChecklist ? "▴" : "▾" }}
                    </button>
                    <span class="muted-xs">已问记录 {{ currentCand.asked_questions?.length ?? 0 }} 条（防重复）</span>
                  </div>
                  <div v-if="showRubricChecklist && rubric" class="rubric-check-list">
                    <div v-for="(rq, rIdx) in rubric.custom_questions" :key="rIdx" class="rubric-check-row">
                      <label style="display:inline-flex;align-items:flex-start;gap:6px;cursor:pointer;flex:1;">
                        <input
                          type="checkbox"
                          :checked="(currentCand.covered_rubric_questions ?? []).includes(rq)"
                          @change="toggleRubricCovered(rq)"
                        />
                        <span :class="{ 'line-through': (currentCand.covered_rubric_questions ?? []).includes(rq) }">{{ rq }}</span>
                      </label>
                      <button class="btn-tiny" @click="useRubricQuestionNow(rq)">立即问</button>
                    </div>
                  </div>
                </template>
              </div>
            </div>

            <!-- 下部常驻：实时语音与对话实录面板（独立滚动，底部常驻实时字幕与自动分析状态） -->
            <div class="live-stream-panel">
              <div class="live-stream-head">
                <div style="display:flex;align-items:center;gap:8px;min-width:0;">
                  <span class="section-cap" style="margin:0;color:var(--text-1);">
                    实时语音与对话实录 ({{ currentCand.utterances.length }})
                  </span>
                  <span v-if="asrStatusMsg" class="muted-xs truncate">· {{ asrStatusMsg }}</span>
                </div>
                <div style="display:flex;align-items:center;gap:6px;flex-shrink:0;">
                  <span
                    class="auto-state-pill"
                    :class="{ running: analyzing, err: !!autoAnalyzeError, ok: listeningHere && autoAnalyze && !autoAnalyzeError && !analyzing }"
                    :title="autoAnalyzeError || (analyzing ? '正在调用 AI 刷新追问与评分' : '实时自动分析状态')"
                    @click="runLiveAnalysis(false)"
                  >
                    <i class="status-dot" :class="{ on: analyzing || (listeningHere && autoAnalyze && !autoAnalyzeError) }"></i>
                    <span>
                      {{ analyzing ? "实时分析中…" : autoAnalyzeError ? "分析异常 · 点此重试" : (listeningHere && autoAnalyze ? "自动分析运行中" : "自动分析待机") }}
                    </span>
                  </span>
                  <button
                    v-if="reconstructBackup && reconstructBackup.candId === currentCand.id"
                    class="btn-mini"
                    title="恢复原声重构前的原始实录"
                    @click="undoAudioReconstruct"
                  >
                    撤销重构
                  </button>
                  <button class="btn-mini" @click="swapAllRoles">角色全互换</button>
                  <button class="btn-mini" @click="clearCurrentUtterances">清空</button>
                </div>
              </div>

              <div ref="docPaneRef" class="transcript-scroll">
                <div v-if="!currentCand.utterances.length && !partialText" class="transcript-empty">
                  <template v-if="listeningHere">
                    已开启收听，正在等待人声说话…（识别到的每句话会实时显示在这里，并自动触发 AI 追问与评分）
                  </template>
                  <template v-else>
                    点击右上角「开始收听」启动实时语音转写与自动分析，或在下方手动输入一条对话记录。
                  </template>
                </div>

                <div v-for="u in currentCand.utterances" :key="u.id" class="talk-row">
                  <div class="talk-role" :class="{ cand: u.role !== 'interviewer' }" @click="toggleRole(u.id)">
                    {{ u.role === "interviewer" ? "面试官" : currentCand.name }}
                  </div>
                  <div class="talk-text">
                    {{ u.text }}
                    <span v-if="u.audio_note" class="audio-tag">{{ u.audio_note }}</span>
                    <span class="talk-ts num">{{ u.ts }}</span>
                  </div>
                </div>
              </div>

              <!-- 底部常驻实时语音字幕与电平条（永不滚出视野） -->
              <div class="live-caption-dock" :class="{ active: listeningHere, hasText: !!partialText }">
                <div class="caption-left">
                  <span class="live-dot" :class="{ pulse: listeningHere }"></span>
                  <span class="caption-tag">{{ listeningHere ? (audioMode === "dual" ? "双轨收听中" : "单麦收听中") : "未收听" }}</span>
                  <div class="meter" title="实时麦克风拾音电平">
                    <i :style="{ width: `${listeningHere ? Math.max(4, audioLevel) : 0}%` }"></i>
                  </div>
                </div>
                <div class="caption-text">
                  <template v-if="partialText">
                    <b>正在识别：</b>{{ partialText }}
                  </template>
                  <template v-else-if="listeningHere">
                    <span class="muted-xs">正在实时收音，等待说话…（若电平条不动请点顶部「设备」切换麦克风）</span>
                  </template>
                  <template v-else>
                    <span class="muted-xs">点击顶部「开始收听」后，这里将实时滚动显示当前语音识别内容</span>
                  </template>
                </div>
              </div>

              <div v-if="listening && sessionCand && !listeningHere" class="session-bar">
                <span class="truncate">正在为「{{ sessionCand.name }}」收听，对话和录音会记到对方名下</span>
                <button class="btn-tiny" @click="backToSession">回到本场</button>
              </div>

              <div v-if="systemAudioSilent && listeningHere" class="auto-err-bar">
                <span>{{ SYSTEM_AUDIO_HINT }}</span>
              </div>
              <div v-if="asrError" class="auto-err-bar">
                <span class="truncate">语音转写异常：{{ asrError }}</span>
                <div style="display:flex;gap:6px;flex-shrink:0;">
                  <button class="btn-tiny" @click="activeTab = 'settings'; settingsSubTab = 'asr'">去设置</button>
                  <button class="btn-tiny" @click="openListenTest">自检测试</button>
                </div>
              </div>

              <div v-if="autoAnalyzeError" class="auto-err-bar">
                <span class="truncate">自动分析失败：{{ autoAnalyzeError }}</span>
                <button class="btn-tiny" @click="runLiveAnalysis(false)">立即重试</button>
              </div>

              <div class="quick-input" style="margin:0;padding:8px 12px;border-top:1px solid var(--border);">
                <input
                  v-model="newNoteText"
                  placeholder="也可手动补充一条对话记录，回车写入（再点「立即追问」即可分析）…"
                  @keyup.enter="appendManualUtterance"
                />
                <button class="btn-mini" @click="appendManualUtterance">记录</button>
              </div>
            </div>
          </section>

          <!-- 右侧实时评分；综评、雷达与终评报告在「面试结果」选项卡 -->
          <aside class="inspector">
            <div class="score-head">
              <div style="display:flex;flex-direction:column;gap:2px;">
                <span class="score-big num" :class="{ unrated: avgScore(currentCand) === '待评' }">{{ avgScore(currentCand) }}</span>
                <span class="score-source-pill">{{ currentCand.score_source || "待评估" }}</span>
              </div>
              <span class="verdict-pill">{{ currentCand.verdict }}</span>
            </div>
            <div v-if="scoreDeltaInfo(currentCand)" class="delta-box num" :class="{ up: (scoreDeltaInfo(currentCand)?.diff ?? 0) > 0, down: (scoreDeltaInfo(currentCand)?.diff ?? 0) < 0 }">
              {{ currentCand.rounds?.length ? "上一轮" : "简历初评" }} <b>{{ scoreDeltaInfo(currentCand)?.from }}</b> → 实时 <b>{{ scoreDeltaInfo(currentCand)?.to }}</b>
              <span class="delta-tag">{{ scoreDeltaInfo(currentCand)?.label }}</span>
            </div>
            <div v-if="currentCand.score_trail" class="trail-box num">
              初筛 <b>{{ currentCand.score_trail.from_score.toFixed(1) }}</b> → 实测 <b>{{ currentCand.score_trail.to_score.toFixed(1) }}</b>
              <span v-if="currentCand.score_trail.cleared.length"> · 已消疑 {{ currentCand.score_trail.cleared.length }} 项</span>
            </div>
            <p v-if="currentCand.progress_summary" class="muted-sm" style="margin-top:-10px;">
              {{ currentCand.progress_summary }}
            </p>

            <!-- jj-core 动态岗位维度评分（开启 jj-core 后按岗位画像自动生成，支持面试中途按对话重算） -->
            <div v-if="currentCand.jj_dim_scores?.length || (jjReady && currentPos?.jj_profile_json)" class="jj-dims-box num">
              <div class="section-cap" style="margin-bottom:4px;display:flex;justify-content:space-between;align-items:center;gap:6px;">
                <span style="display:inline-flex;align-items:center;gap:5px;">
                  <span>jj-core 岗位维度</span>
                  <span class="v2-badge">v2</span>
                </span>
                <button
                  v-if="jjReady && currentPos?.jj_profile_json"
                  class="btn-tiny"
                  :disabled="recalculatingJj"
                  title="结合当前已产生的面试对话，让 jj-core 引擎重新计算各维度分与演变轨迹"
                  @click="runJjLiveRecalc"
                >
                  {{ recalculatingJj ? "重算中…" : "按对话重算" }}
                </button>
              </div>
              <div v-if="!currentCand.jj_dim_scores?.length" class="muted-xs">
                点击右上角「按对话重算」或「AI 解析简历」即可生成本岗位动态维度分
              </div>
              <div v-for="(d, di) in currentCand.jj_dim_scores ?? []" :key="di" class="jj-dim-row">
                <div class="metric-top">
                  <span class="truncate" :title="d.name">{{ d.name }}</span>
                  <b>{{ d.score.toFixed(1) }}</b>
                </div>
                <div class="jj-dim-bar">
                  <i :style="{ width: `${Math.min(100, d.score > 10 ? d.score : d.score * 10)}%` }"></i>
                </div>
                <div v-if="d.note" class="dim-note">{{ d.note }}</div>
              </div>
            </div>

            <!-- v2 红线必核项（不计分，一票否决） -->
            <div v-if="currentCand.veto_checks?.length" class="veto-box">
              <div class="section-cap" style="margin-bottom:6px;">红线必核（v2 不计分 · 点击切换）</div>
              <div
                v-for="(v, vi) in currentCand.veto_checks"
                :key="vi"
                class="veto-row"
                @click="cycleVetoStatus(vi)"
              >
                <span class="truncate">{{ v.name }}</span>
                <span class="veto-pill" :class="v.status">
                  {{ v.status === "pass" ? "通过" : v.status === "fail" ? "否决" : "待核" }}
                </span>
              </div>
            </div>

            <div class="metric-list num">
              <div v-for="d in dims" :key="d.key" class="metric-row">
                <div class="metric-top"><span>{{ d.name }} <small class="dim-weight-tag" title="占均分的权重">{{ weightShare(d, dims) }}</small></span><b :class="{ unrated: !isRated(dimScore(currentCand.scores, d.key).score) }">{{ formatDimScore(dimScore(currentCand.scores, d.key).score) }}</b></div>
                <input
                  :value="dimScore(currentCand.scores, d.key).score"
                  class="score-slider"
                  type="range"
                  min="0"
                  max="10"
                  step="0.5"
                  :aria-label="d.name"
                  @input="setDimScore(currentCand, d.key, ($event.target as HTMLInputElement).value)"
                  @change="persistScoreEdit"
                />
                <div v-if="dimScore(currentCand.scores, d.key).note && dimScore(currentCand.scores, d.key).note !== '待考察'" class="dim-note">{{ dimScore(currentCand.scores, d.key).note }}</div>
              </div>
            </div>
          </aside>
        </div>
      </template>

      <!-- 视图 1 空态：当前岗位尚未上传简历 -->
      <section v-else-if="activeTab === 'cockpit' && !currentCand && currentPos" class="page-pad">
        <h2 class="page-h2">{{ currentPos.title }}</h2>
        <p class="muted-sm" style="margin-bottom:18px;">该岗位下还没有上传简历，你可以直接将简历文件（PDF / Word / Markdown）拖入窗口，或点击下方按钮。</p>
        <div style="display:flex;gap:10px;">
          <button class="btn-primary-sm" @click="handleImportPdf(currentPos)">+ 上传简历到此岗位</button>
          <button class="btn-mini" @click="newCandModalOpen = true">+ 新建空白候选人</button>
          <button class="btn-mini" @click="activeTab = 'rubric'">编辑岗位标准 / 粘贴 JD</button>
        </div>
      </section>

      <!-- 视图 2：横向对比总榜 -->
      <section v-else-if="activeTab === 'leaderboard' && currentPos" class="page-pad">
        <div class="page-head-row">
          <div>
            <h2 class="page-h2">横向对比总榜 · {{ currentPos.title }}</h2>
            <p class="muted-sm">仅汇总当前岗位下的 {{ candidates.length }} 位候选人，支持按格式导出移交下一环。</p>
          </div>
          <ExportBar label="导出总榜" :busy="exportingFmt" @export="handleExportPosition" />
        </div>
        <div class="table-box">
          <table class="num">
            <thead>
              <tr><th>候选人</th><th>初评</th><th v-for="d in dims" :key="d.key" :title="`权重 ${weightShare(d, dims)}`">{{ d.name }}</th><th>加权均分</th><th>面试进度</th><th>存疑</th><th>定性</th></tr>
            </thead>
            <tbody>
              <tr v-for="c in candidates" :key="c.id" @click="selectedId = c.id; activeTab = 'cockpit'" style="cursor:pointer;">
                <td><b>{{ c.name }}</b></td>
                <td>{{ c.tier }}</td>
                <td v-for="d in dims" :key="d.key">{{ formatDimScore(dimScore(c.scores, d.key).score) }}</td>
                <td><b>{{ avgScore(c) }}</b></td>
                <td>
                  <span class="rf-pips">
                    <i
                      v-for="cell in roundCells(c, listening && sessionCandId === c.id, dims)"
                      :key="cell.key"
                      :class="[cell.state, cell.conclusion]"
                      :title="`${cell.label}：${cell.text}`"
                    >{{ cell.label[0] }}</i>
                  </span>
                </td>
                <td><span v-if="openDoubts(c.signals).length" class="rf-tree-doubt num">{{ openDoubts(c.signals).length }}</span><span v-else class="muted-xs">无</span></td>
                <td><span class="verdict-pill">{{ c.verdict }}</span></td>
              </tr>
            </tbody>
          </table>
        </div>
        <PositionResults :position="currentPos" :busy="exportingFmt" @export="handleExportResults" @open="openRoundResult" />
      </section>

      <!-- 视图 3：岗位列表与岗位标准 / JD 管理 -->
      <section v-else-if="activeTab === 'rubric'" class="rubric-split">
        <!-- 左侧：全部岗位列表 -->
        <aside class="pos-mgr-list">
          <div class="section-head" style="margin-bottom:10px;">
            <b style="font-size:13.5px;">全部岗位 ({{ positions.length }})</b>
            <button class="btn-primary-sm" style="padding:4px 10px;font-size:12px;" @click="newPosModalOpen = true">+ 新建岗位</button>
          </div>
          <div class="pos-cards">
            <div
              v-for="p in positions"
              :key="p.id"
              class="pos-mgr-card"
              :class="{ active: currentPos?.id === p.id, 'drop-target': dragHoverPosId === p.id }"
              :data-drop-pos-id="p.id"
              @click="selectPosition(p, true)"
            >
              <div class="pos-mgr-top">
                <span style="display:inline-flex;align-items:center;gap:6px;min-width:0;">
                  <b class="truncate">{{ p.title }}</b>
                  <span v-if="p.jj_profile_json" class="v2-badge" title="已绑定 jj-core v2 岗位画像">v2</span>
                </span>
                <button
                  v-if="positions.length > 1"
                  class="tree-icon danger"
                  title="删除岗位"
                  @click.stop="deletePositionNode(p)"
                >×</button>
              </div>
              <div class="muted-xs num">
                简历 {{ p.candidates.length }} 份 · 母题 {{ p.rubric.custom_questions.length }} 条 · {{ p.created_at }}
              </div>
            </div>
          </div>
        </aside>

        <!-- 右侧：当前选中岗位的 JD 导入拆解与 Rubric 详情 -->
        <div v-if="rubric && currentPos" class="rubric-detail">
          <div class="page-head-row">
            <div>
              <h2 class="page-h2">{{ currentPos.title }}</h2>
              <p class="muted-sm">支持粘贴 JD 或导入岗位文件（TXT/MD/Word/PDF/JSON），AI 自动拆解并绑定到此岗位。</p>
            </div>
            <div style="display:flex;gap:8px;">
              <button class="btn-mini" @click="handleImportPdf(currentPos)">+ 上传简历到此岗位</button>
              <button class="btn-primary-sm" @click="handleSaveRubric">保存岗位标准</button>
            </div>
          </div>

          <div class="form-card" style="margin-bottom: 16px;">
            <div class="section-head" style="margin:0;">
              <span style="font-size:13px;font-weight:600;">从岗位需求（JD）快速生成</span>
              <div style="display:flex;gap:8px;flex-wrap:wrap;">
                <button class="btn-mini" @click="handlePickJdFile">导入 JD 文件 (.txt/.md/.doc/.docx/.pdf)</button>
                <button v-if="config?.jj_enabled" class="btn-mini" :disabled="optimizingJd" @click="handleJjOptimizeJd">
                  {{ optimizingJd ? "优化中…" : "jj-core 优化 JD" }}
                </button>
                <button class="btn-primary-sm" :disabled="parsingJd" @click="handleParseJd">
                  {{ parsingJd ? "AI 拆解中…" : "AI 自动拆解为岗位标准" }}
                </button>
              </div>
            </div>
            <textarea
              v-model="jdPasteText"
              rows="4"
              placeholder="直接粘贴从 Boss 直聘 / 飞书 / 微信复制的完整岗位 JD 文本，或点击右上角导入本地岗位文件…"
              class="jd-input"
            ></textarea>
          </div>
          <div class="form-card">
            <label class="field"><span>目标岗位</span><input v-model="rubric.role_title" /></label>
            <label class="field"><span>培养定位</span><textarea v-model="rubric.core_goal" rows="2"></textarea></label>
            <label class="field"><span>性格与偏好</span><textarea v-model="rubric.key_traits" rows="2"></textarea></label>
            <label class="field"><span>务实标准</span><textarea v-model="rubric.pragmatic_bar" rows="2"></textarea></label>
            <label class="field"><span>贯穿全场的通用母题（每行一条）</span><textarea v-model="rubricQuestionsText" rows="5"></textarea></label>
            <DimensionEditor v-model="dimsDraft" />
            <div class="grid-2">
              <label class="field">
                <span>红线一票否决必核项（v2 不计分，每行一条）</span>
                <textarea v-model="vetoRulesText" rows="3" placeholder="例如：诚实不硬编&#10;接受客户现场短期驻场"></textarea>
              </label>
              <label class="field">
                <span>面试防雷包装词（顿号或逗号分隔）</span>
                <textarea v-model="antiFraudText" rows="3" placeholder="例如：精通、主导架构、独立负责千人级"></textarea>
              </label>
            </div>
          </div>
        </div>
      </section>

      <!-- 视图 4：全局设置（含 模型与本地 CLI / 语音转写与声纹 / 外观与通用） -->
      <section v-else-if="activeTab === 'settings' && config" class="page-pad">
        <div class="page-head-row">
          <div>
            <h2 class="page-h2">全局设置</h2>
            <p class="muted-sm">统一管理模型与本地 CLI、语音转写与声纹、外观主题及版本信息。</p>
          </div>
          <div style="display:flex;gap:8px;flex-wrap:wrap;">
            <button class="btn-mini" @click="handleResetConfig">恢复默认</button>
            <button class="btn-primary-sm" :disabled="switchingEngine" @click="handleSaveConfig">保存全局设置</button>
          </div>
        </div>

        <div class="sub-tabs">
          <button :class="{ active: settingsSubTab === 'models' }" @click="settingsSubTab = 'models'">模型与本地 CLI</button>
          <button :class="{ active: settingsSubTab === 'jjcore' }" @click="settingsSubTab = 'jjcore'">鉴见平台 jj-core</button>
          <button :class="{ active: settingsSubTab === 'strategy' }" @click="settingsSubTab = 'strategy'">出题策略与提示词</button>
          <button :class="{ active: settingsSubTab === 'asr' }" @click="settingsSubTab = 'asr'">语音转写与声纹</button>
          <button :class="{ active: settingsSubTab === 'general' }" @click="settingsSubTab = 'general'">外观与快捷键</button>
        </div>

        <!-- 子页 1：模型与本地 CLI -->
        <div v-if="settingsSubTab === 'models'">
          <div style="display:flex;gap:8px;margin-bottom:14px;flex-wrap:wrap;">
            <button class="btn-mini" :disabled="detectingCli" @click="runCliDetect">
              {{ detectingCli ? "检测中…" : "重新检测本地 CLI" }}
            </button>
            <button class="btn-mini" :disabled="testingEngine" @click="runTestEngine">
              {{ testingEngine ? "测试中…" : "测试引擎连通性" }}
            </button>
            <button class="btn-mini" :disabled="loadingModels" @click="refreshModelLists">
              {{ loadingModels ? "读取模型中…" : "刷新模型列表" }}
            </button>
            <button class="btn-mini" @click="runCheckAgyAuth">检测 AGY 登录态</button>
          </div>

          <div v-if="testResult" class="test-banner">{{ testResult }}</div>

          <div class="cli-grid">
            <div v-for="tool in cliTools" :key="tool.id" class="cli-card" :class="{ ok: tool.available }">
              <div class="cli-top">
                <span class="cli-name">
                  <i class="status-dot" :class="{ on: tool.available }"></i>
                  {{ tool.name }}
                </span>
                <button
                  v-if="tool.available && tool.category === 'ai_cli'"
                  class="btn-mini"
                  @click="pickCliAsBackend(tool)"
                >
                  {{ config.analyzer_backend === tool.id ? "当前主引擎" : "设为引擎" }}
                </button>
              </div>
              <div class="cli-meta" v-if="tool.available">{{ tool.version }} · {{ tool.path }}</div>
              <div class="cli-meta" v-else>{{ tool.note }}</div>
            </div>
          </div>

          <div class="form-card" style="margin-top: 16px;">
            <p v-if="engineModels.note" class="muted-xs">{{ engineModels.note }}</p>
            <div class="grid-2">
              <label class="field">
                <span>主分析引擎</span>
                <select v-model="config.analyzer_backend" @change="handleEngineChange">
                  <option value="agy">Antigravity CLI (agy · 双通道与原声推荐)</option>
                  <option value="claude">Claude Code CLI</option>
                  <option value="codex">OpenAI Codex CLI</option>
                  <option value="gemini">Gemini CLI</option>
                  <option value="ollama">Ollama 本地模型</option>
                  <option value="openai_compatible">OpenAI 兼容接口（vLLM / DeepSeek 等）</option>
                </select>
              </label>
              <label class="field">
                <span>自定义 CLI 可执行路径（可选）</span>
                <input v-model="config.custom_cli_path" placeholder="留空自动从系统 PATH 解析" @change="loadEngineModels" />
              </label>
              <template v-if="config.analyzer_backend !== 'openai_compatible'">
                <label class="field">
                  <span>Track A · 实时文字分析模型</span>
                  <select v-model="config.text_model" :disabled="loadingModels">
                    <option v-if="!config.text_model" value="" disabled>请选择模型</option>
                    <option v-for="m in modelOptions(engineModels, config.text_model)" :key="m.id" :value="m.id">{{ m.label }}</option>
                  </select>
                </label>
                <label class="field">
                  <span>Track B · 原声对照复核模型（仅 agy 引擎可用）</span>
                  <select v-model="config.audio_model" :disabled="loadingModels || config.analyzer_backend !== 'agy'">
                    <option v-if="!config.audio_model" value="" disabled>请选择模型</option>
                    <option v-for="m in modelOptions(engineModels, config.audio_model)" :key="m.id" :value="m.id">{{ m.label }}</option>
                  </select>
                </label>
                <label class="field">
                  <span>简历 PDF / 扫描件解析模型</span>
                  <select v-model="config.parse_model" :disabled="loadingModels">
                    <option v-if="!config.parse_model" value="" disabled>请选择模型</option>
                    <option v-for="m in modelOptions(engineModels, config.parse_model)" :key="m.id" :value="m.id">{{ m.label }}</option>
                  </select>
                </label>
              </template>
              <label class="field">
                <span>{{ config.analyzer_backend === "openai_compatible" ? "OpenAI 兼容模型" : "OpenAI 兼容模型（兜底）" }}</span>
                <!-- 部分兼容服务不提供 /models 接口，此时才允许手工填写 -->
                <input v-if="openaiModelManual" v-model="config.openai_model" />
                <select v-else v-model="config.openai_model" :disabled="!openaiModels.models.length">
                  <option v-if="!config.openai_model" value="" disabled>请选择模型</option>
                  <option v-for="m in modelOptions(openaiModels, config.openai_model)" :key="m.id" :value="m.id">{{ m.label }}</option>
                </select>
                <span v-if="openaiModels.note" class="muted-xs">{{ openaiModels.note }}</span>
              </label>
              <label class="field">
                <span>OpenAI 兼容 Base URL（主 CLI 失败自动兜底）</span>
                <input v-model="config.openai_base_url" @change="loadOpenaiModels" />
              </label>
              <label class="field">
                <span>OpenAI 兼容 API Key</span>
                <input v-model="config.openai_api_key" type="password" placeholder="sk-..." @change="loadOpenaiModels" />
              </label>
            </div>
            <label class="strategy-item">
              <input v-model="config.qwen_fallback_enabled" type="checkbox" />
              <div>
                <b>主引擎不可用时用千问兜底</b>
                <p class="muted-xs">
                  覆盖实时分析、终评报告、文字版简历与 JD 解析、原声复核；优先于 OpenAI 兼容兜底，与语音转写共用百炼 API Key。
                </p>
                <p v-if="config.qwen_fallback_enabled && !config.dashscope_api_key.trim()" class="muted-xs">
                  尚未填写百炼 API Key，兜底不会生效。
                  <button class="btn-tiny" @click.prevent="settingsSubTab = 'asr'">去填写</button>
                </p>
              </div>
            </label>
            <div v-if="config.qwen_fallback_enabled" class="grid-2">
              <label class="field">
                <span>千问文字分析模型</span>
                <select v-model="config.qwen_text_model">
                  <option v-for="m in QWEN_TEXT_MODELS" :key="m.id" :value="m.id">{{ m.label }}</option>
                </select>
              </label>
              <label class="field">
                <span>千问原声复核模型</span>
                <select v-model="config.qwen_audio_model">
                  <option v-for="m in QWEN_AUDIO_MODELS" :key="m.id" :value="m.id">{{ m.label }}</option>
                </select>
              </label>
            </div>
          </div>
        </div>

        <!-- 子页：鉴见平台 jj-core 配置项 -->
        <div v-else-if="settingsSubTab === 'jjcore'" class="form-card">
          <div class="section-head" style="margin:0;">
            <div>
              <span style="font-size:13.5px;font-weight:600;">鉴见能力平台（jj-core）集成配置</span>
              <p class="muted-xs" style="margin-top:2px;">
                全配置化接入：开启后自动优先使用平台 v2 岗位画像、JD 优化、初筛匹配、面后引擎重算（FromScore → ToScore）与 V3 知识库；关闭或断网时无缝走本地离线引擎。
              </p>
            </div>
            <button class="btn-primary-sm" :disabled="testingJj" @click="runJjCheckConnection">
              {{ testingJj ? "验证中…" : "验证连接与权限" }}
            </button>
          </div>

          <div v-if="jjStatusText" class="test-banner" style="margin:0;">{{ jjStatusText }}</div>

          <label class="strategy-item">
            <input v-model="config.jj_enabled" type="checkbox" />
            <div>
              <b>启用 jj-core 平台增强引擎</b>
              <p class="muted-xs">勾选并填好下方服务地址与 API Key 后生效（记得点击右上角「保存全局设置」）。</p>
            </div>
          </label>

          <div class="grid-2">
            <label class="field">
              <span>jj-core 服务地址（Base URL，不带 /core）</span>
              <input v-model="config.jj_base_url" placeholder="http://127.0.0.1:9010" />
            </label>
            <label class="field">
              <span>API Key（管理后台创建，格式 jjk_xxx.secret）</span>
              <input v-model="config.jj_api_key" type="password" placeholder="jjk_..." />
            </label>
            <label class="field">
              <span>默认终端用户标识（X-JJ-Subject，用于计量记账）</span>
              <input v-model="config.jj_subject" placeholder="user:interviewer" />
            </label>
            <div class="field">
              <span>已检测到的能力范围</span>
              <div class="muted-xs" style="padding-top:8px;">
                <template v-if="jjMe">
                  版本 {{ jjMe.service_version }} ｜ 引擎：{{ jjMe.has_engine ? "已授权" : "未授权" }} ｜ V3 知识库：{{ jjMe.has_library ? "已授权" : "未授权" }}
                </template>
                <template v-else>点击右上角「验证连接与权限」检测当前地址与 Key</template>
              </div>
            </div>
          </div>

          <div class="jj-cap-section">
            <div class="section-cap" style="margin-bottom:8px;">已集成的 6 项鉴见核心能力与当前激活状态</div>
            <div class="jj-cap-grid">
              <div v-for="(cap, ci) in jjCapabilities" :key="ci" class="jj-cap-card" :class="{ ok: cap.active }">
                <div class="jj-cap-head">
                  <i class="status-dot" :class="{ on: cap.active }"></i>
                  <b>{{ cap.name }}</b>
                </div>
                <div class="muted-xs">{{ cap.detail }}</div>
              </div>
            </div>
          </div>
        </div>

        <!-- 子页 2：出题策略与提示词（可视化管理 5 大智能出题能力） -->
        <div v-else-if="settingsSubTab === 'strategy'" class="form-card">
          <div class="section-head" style="margin:0;">
            <span style="font-size:13.5px;font-weight:600;">AI 实时出题策略引擎（全部实时生效，便于持续调优）</span>
          </div>
          <div class="strategy-list">
            <label class="strategy-item">
              <input v-model="config.q_avoid_repeat" type="checkbox" />
              <div>
                <b>1. 禁止重复已问问题</b>
                <p class="muted-xs">自动记录已标「已问」的问题历史并注入下一次分析，杜绝模型换壳重问。</p>
              </div>
            </label>
            <label class="strategy-item">
              <input v-model="config.q_auto_fill_blindspots" type="checkbox" />
              <div>
                <b>2. 母题覆盖追踪 + 评分盲区自动补盲</b>
                <p class="muted-xs">自动识别岗位 Rubric 尚未覆盖的必问母题，以及岗位评分维度中仍处于「待评」的空白项，优先补齐区分度。</p>
              </div>
            </label>
            <label class="strategy-item">
              <input v-model="config.q_dual_track_mode" type="checkbox" />
              <div>
                <b>3. 双轨互补出题（1 深挖 + 1 补盲/转场）</b>
                <p class="muted-xs">固定生成 1 条顺着候选人刚才回答往下刨一层的「深挖题」+ 1 条切入未覆盖母题或简历疑点的「补盲题」。</p>
              </div>
            </label>
            <label class="strategy-item">
              <input v-model="config.q_include_watch_for" type="checkbox" />
              <div>
                <b>4. 附带「判别要点（绿旗 / 红旗）」</b>
                <p class="muted-xs">每条追问下方附一行极简判别标准：答出什么算真懂（绿旗）、什么话术说明在背八股或硬编（红旗）。</p>
              </div>
            </label>
            <label class="strategy-item">
              <input v-model="config.q_lock_active_on_refresh" type="checkbox" />
              <div>
                <b>5. 自动刷新锁定当前主问题（防念到一半跳走）</b>
                <p class="muted-xs">15 秒自动刷新回来时，若当前主问题尚未点「已问」，不粗暴替换，而是把新题放入备选条供随时切换。</p>
              </div>
            </label>
          </div>
          <div class="grid-2" style="padding-top:10px;border-top:1px solid var(--border);">
            <label class="field">
              <span>预计单场面试总时长（分钟，用于前/中/后三段节奏感知）</span>
              <input v-model.number="config.q_target_duration_min" type="number" min="10" max="180" />
            </label>
            <div class="field">
              <span>节奏阶段划分说明</span>
              <div class="muted-xs" style="padding-top:6px;">
                前 25%：破冰与简历核验 ｜ 25%~75%：项目与 AI 实战深挖 ｜ 后 25%：母题收口、驻场与态度确认
              </div>
            </div>
          </div>
          <label class="field">
            <span>自定义追加出题纪律（可选，直接注入实时分析 Prompt）</span>
            <textarea
              v-model="config.q_custom_rules"
              rows="3"
              placeholder="例如：不要问纯算法刷题，重点追问线上故障排查与真实业务交付中的取舍…"
            ></textarea>
          </label>
        </div>

        <!-- 子页 3：语音转写与声纹 -->
        <div v-else-if="settingsSubTab === 'asr'" class="form-card">
          <div class="section-head" style="margin:0;">
            <span style="font-size:13px;font-weight:600;">拾音设备路由（适配 Mac + iPhone / 蓝牙耳机场景）</span>
            <div style="display:flex;gap:8px;flex-wrap:wrap;">
              <button class="btn-mini" @click="refreshAudioDevices(true)">刷新设备列表</button>
              <button class="btn-mini" @click="vpModalOpen = true">管理面试官声纹 ({{ voiceprints.length }})</button>
              <button class="btn-mini" @click="openListenTest">试音与 ASR 自检</button>
            </div>
          </div>
          <div class="grid-2">
            <label class="field">
              <span>主麦克风（单麦模式 / 双轨面试官通道）</span>
              <select v-model="config.mic_device_id">
                <option value="">默认系统输入设备</option>
                <option v-for="d in audioDevices" :key="d.deviceId" :value="d.deviceId">{{ d.label }}</option>
              </select>
            </label>
            <label class="field">
              <span>对手/候选人通道（双轨模式，支持耳机虚拟声卡 / iPhone 麦）</span>
              <select v-model="config.secondary_device_id">
                <option value="display">{{ autoChannelLabel }}</option>
                <option v-for="d in audioDevices" :key="d.deviceId" :value="d.deviceId">设备：{{ d.label }}</option>
              </select>
            </label>
          </div>
          <p class="muted-xs" style="margin-top:-6px;">
            <template v-if="IS_MAC">线上双轨会直接采集本机播放的声音作为候选人，戴耳机也可以用，首次使用需允许系统录音。收听期间请关闭音乐等其他声音。macOS 低于 14.4 时可用虚拟声卡：</template>
            提示：戴耳机沟通时，可将系统输出设为含 BlackHole / Loopback 的多输出设备，此处对手通道选 BlackHole、主麦选耳机麦或 iPhone 连续互通麦，即可零串音双向拾音。
          </p>
          <div class="grid-2" style="padding-top:10px;border-top:1px solid var(--border);">
            <label class="field">
              <span>阿里云百炼 DashScope API Key（实时 ASR 必填）</span>
              <input v-model="config.dashscope_api_key" type="password" placeholder="sk-..." />
            </label>
            <label class="field">
              <span>实时转写模型</span>
              <input v-model="config.dashscope_asr_model" />
            </label>
            <label class="field">
              <span>面试官声纹匹配阈值（{{ config.speaker_threshold.toFixed(2) }}，默认 0.40；候选人被认成面试官就调高，反之调低）</span>
              <input v-model.number="config.speaker_threshold" type="range" min="0.2" max="0.7" step="0.01" />
            </label>
            <label class="field">
              <span>文字自动分析 / 原声切片间隔（秒）</span>
              <div style="display:flex;gap:8px;">
                <input v-model.number="config.auto_analyze_interval_sec" type="number" min="8" max="120" />
                <input v-model.number="config.audio_chunk_sec" type="number" min="30" max="300" />
              </div>
            </label>
            <label class="field" style="grid-column: 1 / -1;">
              <span>Track B 自动原声对照复核（需 agy + ffmpeg）</span>
              <label style="display:inline-flex;align-items:center;gap:8px;margin-top:6px;cursor:pointer;">
                <input v-model="config.audio_analysis_enabled" type="checkbox" />
                <span>每满切片时长自动把 MP3 与同窗 ASR 文本送给大模型对照复核，停止时补完尾片</span>
              </label>
            </label>
          </div>
        </div>

        <!-- 子页 3：外观与通用 -->
        <div v-else class="form-card">
          <div class="grid-2">
            <label class="field">
              <span>界面主题</span>
              <select v-model="config.theme" @change="applyTheme(config.theme)">
                <option value="dark">深邃炭黑（深色默认）</option>
                <option value="light">柔和冷灰（浅色）</option>
              </select>
            </label>
            <label class="field">
              <span>界面语言</span>
              <select v-model="config.locale">
                <option value="zh-CN">简体中文</option>
                <option value="zh-TW">繁體中文</option>
                <option value="en">English</option>
                <option value="ja">日本語</option>
              </select>
            </label>
          </div>
          <div style="padding-top:12px;border-top:1px solid var(--border);font-size:12.5px;color:var(--text-2);display:flex;flex-direction:column;gap:6px;">
            <div><b>效率快捷键速查：</b></div>
            <div class="shortcut-grid muted-xs">
              <span><kbd>Esc</kbd> 关闭当前弹窗</span>
              <span><kbd>⌘ / Ctrl + Enter</kbd> 驾驶舱立即追问</span>
              <span><kbd>⌘ / Ctrl + Shift + H</kbd> 切换伴随浮窗</span>
              <span><kbd>⌘ / Ctrl + K</kbd> 搜索候选人</span>
            </div>
            <div style="margin-top:6px;display:flex;align-items:center;gap:10px;">
              <span><b>产品版本：</b>Interview Copilot Desktop v{{ APP_VERSION }}</span>
              <button class="btn-mini" :disabled="checkingUpdate" @click="runUpdateCheck(true)">{{ checkingUpdate ? "正在检查…" : "检查更新" }}</button>
            </div>
            <div><b>出品署名：</b>M&amp;J Group（473276@qq.com）</div>
            <div><b>数据安全：</b>所有岗位标准、简历记录、录音 MP3 与配置文件均原子写入本机应用数据目录，不上传至任何第三方服务器。</div>
          </div>
        </div>
      </section>
    </div>
  </div>

  <!-- 完整简历查看 / 编辑 / 打开原件弹窗 -->
  <div v-if="resumeModalOpen && currentCand" class="modal-mask" @click.self="resumeModalOpen = false">
    <div class="modal-box">
      <div class="modal-head">
        <b>简历详情 · {{ currentCand.name }}（{{ currentCand.tier }}）</b>
        <div style="display:flex;gap:6px;flex-wrap:wrap;">
          <button v-if="currentCand.resume_pdf" class="btn-primary-sm" @click="handleOpenOriginalPdf">打开原件</button>
          <button class="btn-mini" @click="handleReplacePdf">{{ currentCand.resume_pdf ? "替换简历" : "补传简历" }}</button>
          <button class="btn-mini" :disabled="parsingResume" @click="runParseResumeAi">{{ parsingResume ? "解析中…" : "AI 重解析" }}</button>
          <button class="btn-mini" @click="saveResumeTextEdit">保存正文</button>
          <button class="btn-mini" @click="resumeModalOpen = false">关闭</button>
        </div>
      </div>
      <div style="padding:12px 18px;border-bottom:1px solid var(--border);font-size:12px;color:var(--text-2);display:flex;flex-direction:column;gap:4px;">
        <div><b>重点核查项：</b>{{ currentCand.focus_points.join(" ｜ ") || "暂无" }}</div>
        <div v-if="currentCand.resume_pdf" class="muted-xs truncate"><b>本地原件：</b>{{ currentCand.resume_pdf }}</div>
      </div>
      <textarea
        v-model="currentCand.resume_text"
        class="resume-editor"
        placeholder="尚未提取到简历正文，可点击上方「补传简历」或「AI 重解析」，也可直接粘贴简历文本…"
      ></textarea>
    </div>
  </div>

  <!-- 编辑候选人信息 / 跨岗位移动弹窗 -->
  <div v-if="editCandModalOpen && currentCand" class="modal-mask" @click.self="editCandModalOpen = false">
    <div class="modal-box" style="max-width:480px;">
      <div class="modal-head">
        <b>编辑候选人 · {{ currentCand.name }}</b>
        <button class="btn-mini" @click="editCandModalOpen = false">取消</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:11px;overflow-y:auto;">
        <div class="grid-2">
          <label class="field"><span>姓名</span><input v-model="currentCand.name" /></label>
          <label class="field"><span>年龄</span><input v-model="currentCand.age" /></label>
          <label class="field">
            <span>初评等级</span>
            <select v-model="currentCand.tier">
              <option v-for="t in ['S','A+','A','A-','B+','B','B-','C']" :key="t" :value="t">{{ t }}</option>
            </select>
          </label>
          <label class="field">
            <span>当前定性</span>
            <select v-model="currentCand.verdict">
              <option v-for="v in ['强烈推荐','重点推进','继续追问','待面试','谨慎/淘汰']" :key="v" :value="v">{{ v }}</option>
            </select>
          </label>
        </div>
        <label class="field"><span>画像标签</span><input v-model="currentCand.role_tag" /></label>
        <label class="field"><span>场次备注</span><input v-model="currentCand.slot" /></label>
        <label class="field"><span>初评摘要</span><textarea v-model="currentCand.summary" rows="2"></textarea></label>
        <label class="field">
          <span>所属岗位（支持跨岗位移动）</span>
          <select v-model="editCandTargetPosId">
            <option v-for="p in positions" :key="p.id" :value="p.id">{{ p.title }}</option>
          </select>
        </label>
        <button class="btn-primary-sm" style="margin-top:4px;padding:9px;" @click="saveEditCandidate">保存修改</button>
      </div>
    </div>
  </div>

  <!-- 新建空白候选人弹窗 -->
  <div v-if="newCandModalOpen" class="modal-mask" @click.self="newCandModalOpen = false">
    <div class="modal-box" style="max-width:440px;">
      <div class="modal-head">
        <b>新建候选人</b>
        <button class="btn-mini" @click="newCandModalOpen = false">取消</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:12px;">
        <label class="field"><span>姓名（必填）</span><input v-model="newCandName" placeholder="例如：张明" /></label>
        <label class="field"><span>年龄（可选）</span><input v-model="newCandAge" placeholder="例如：26岁" /></label>
        <label class="field"><span>场次（可选）</span><input v-model="newCandSlot" placeholder="例如：14:00 线上" /></label>
        <label class="field">
          <span>面试形式</span>
          <select v-model="newCandMode">
            <option value="online">线上视频面试</option>
            <option value="offline">线下会议室面试</option>
          </select>
        </label>
        <button class="btn-primary-sm" style="margin-top:4px;padding:9px;" @click="handleCreateCandidate">创建并进入面试</button>
      </div>
    </div>
  </div>

  <!-- V3 知识库实时查证弹窗（Esc 可关闭） -->
  <div v-if="kbModalOpen" class="modal-mask" @click.self="kbModalOpen = false">
    <div class="modal-box" style="max-width:600px;">
      <div class="modal-head">
        <b>jj-core V3 知识库实时查证</b>
        <button class="btn-mini" @click="kbModalOpen = false">关闭</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:12px;">
        <div class="grid-2">
          <label class="field">
            <span>选择已订阅的知识库</span>
            <select v-model="kbSelectedCode">
              <option v-if="!kbList.length" value="">（暂无可用库，请先在全局设置验证 library 权限）</option>
              <option v-for="k in kbList" :key="k.code" :value="k.code">{{ k.name || k.code }}</option>
            </select>
          </label>
          <label class="field">
            <span>查证问题（回车提问）</span>
            <input v-model="kbQuestion" placeholder="例如：试用期考核红线标准是什么？" @keyup.enter="runKbAsk" />
          </label>
        </div>
        <button class="btn-primary-sm" :disabled="kbAsking || !kbSelectedCode" @click="runKbAsk">
          {{ kbAsking ? "查证中…" : "向知识库查证" }}
        </button>
        <div v-if="kbAnswer" class="form-card" style="padding:14px;">
          <div v-if="!kbAnswer.enough" class="eyebrow warn" style="margin-bottom:4px;">
            ● 知识库资料不足（enough=false），以下为谨慎提示，请勿臆测
          </div>
          <div style="font-size:13px;line-height:1.7;white-space:pre-wrap;">{{ kbAnswer.answer || "未检索到匹配原文" }}</div>
          <div v-if="kbAnswer.cites.length" class="muted-xs" style="margin-top:6px;">
            引用来源：{{ kbAnswer.cites.join(" ｜ ") }}
          </div>
        </div>
      </div>
    </div>
  </div>

  <!-- 面试官声纹管理弹窗（带姓名、标准试音词、实时电平、改名与删除） -->
  <div v-if="vpModalOpen" class="modal-mask" @click.self="vpModalOpen = false">
    <div class="modal-box" style="max-width:560px;">
      <div class="modal-head">
        <b>面试官声纹管理（共 {{ voiceprints.length }} 条）</b>
        <button class="btn-mini" @click="vpModalOpen = false">关闭</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:14px;overflow-y:auto;">
        <div class="form-card" style="padding:14px;gap:10px;">
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
            <b style="font-size:13px;">录入新面试官声纹</b>
            <button class="link-btn" @click="vpScriptIdx = (vpScriptIdx + 1) % VOICE_SCRIPTS.length">换一段试音词</button>
          </div>
          <label class="field">
            <span>面试官姓名 / 称呼</span>
            <input v-model="vpNewName" placeholder="例如：王总 / 张经理 / 技术面试官" />
          </label>
          <div class="script-card">
            <div class="eyebrow" style="margin-bottom:4px;">标准试音词（点击下方按钮后用自然面试语速朗读，共 8 秒）</div>
            <div style="font-size:13.5px;line-height:1.65;color:var(--text-1);">「{{ VOICE_SCRIPTS[vpScriptIdx] }}」</div>
          </div>
          <div style="display:flex;align-items:center;gap:12px;">
            <button
              class="btn-primary-sm"
              style="padding:7px 14px;"
              :disabled="enrollingRemain > 0 || listening"
              @click="enrollVoiceprint"
            >
              {{ enrollingRemain > 0 ? `正在录制声纹… 剩余 ${enrollingRemain}s` : listening ? "请先停止当前收听再录声纹" : "开始 8 秒试音录入" }}
            </button>
            <div class="meter" style="flex:1;height:8px;" title="实时录音声压">
              <i :style="{ width: `${vpLiveLevel}%` }"></i>
            </div>
            <span class="muted-xs num" style="width:36px;text-align:right;">{{ vpLiveLevel }}%</span>
          </div>
        </div>

        <div>
          <div class="section-head" style="margin-bottom:8px;">
            <span class="section-cap" style="margin:0;">已录入的面试官声纹</span>
            <button v-if="voiceprints.length" class="btn-mini" @click="clearVoiceprints">全部清空</button>
          </div>
          <div v-if="!voiceprints.length" class="muted-xs" style="padding:10px 0;">
            暂无已录声纹。请把所有面试官都录入，收听时匹配不上的声音会判定为候选人。
          </div>
          <div v-if="outdatedVoiceprints.length" class="muted-xs" style="padding:4px 0 8px;color:var(--warn);">
            识别模型已升级，标为「需重新录入」的声纹不再参与识别。请删除后重新录入。
          </div>
          <div v-if="voiceprints.length" class="vp-list">
            <div v-for="vp in voiceprints" :key="vp.id" class="vp-item">
              <template v-if="vpEditingId === vp.id">
                <input
                  v-model="vpEditingName"
                  class="vp-rename-in"
                  @keyup.enter="confirmRenameVp(vp)"
                />
                <div style="display:flex;gap:6px;">
                  <button class="btn-primary-sm" style="padding:3px 9px;font-size:11.5px;" @click="confirmRenameVp(vp)">保存</button>
                  <button class="btn-mini" @click="vpEditingId = ''">取消</button>
                </div>
              </template>
              <template v-else>
                <div style="display:flex;align-items:center;gap:8px;min-width:0;">
                  <i class="status-dot" :class="{ on: !vp.outdated }"></i>
                  <b class="truncate">{{ vp.label }}</b>
                  <span v-if="vp.outdated" class="focus-chip warn-chip">需重新录入</span>
                  <span class="muted-xs num">{{ vp.created_at }}</span>
                </div>
                <div style="display:flex;gap:6px;flex-shrink:0;">
                  <button class="btn-mini" @click="startRenameVp(vp)">改名</button>
                  <button class="btn-mini" @click="handleDeleteVoiceprint(vp)">删除</button>
                </div>
              </template>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>

  <!-- 开始收听前：试音与 ASR 连通性自检弹窗 -->
  <div v-if="listenTestModalOpen" class="modal-mask" @click.self="listenTestModalOpen = false">
    <div class="modal-box" style="max-width:540px;">
      <div class="modal-head">
        <b>收听前试音与实时语音自检</b>
        <button class="btn-mini" @click="listenTestModalOpen = false">关闭</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:14px;">
        <div class="form-card" style="padding:14px;gap:10px;">
          <div style="display:flex;align-items:center;justify-content:space-between;">
            <b style="font-size:13px;">1. 麦克风拾音试音（本地 5 秒检测）</b>
            <button class="link-btn" @click="vpScriptIdx = (vpScriptIdx + 1) % VOICE_SCRIPTS.length">换一段试音词</button>
          </div>
          <div class="script-card">
            <div class="muted-xs" style="margin-bottom:4px;">请点击试音后对着麦克风朗读：</div>
            <div style="font-size:13px;line-height:1.6;color:var(--text-1);">「{{ VOICE_SCRIPTS[vpScriptIdx] }}」</div>
          </div>
          <div style="display:flex;align-items:center;gap:10px;">
            <button class="btn-mini" :disabled="micTesting || listening" @click="runMicSelfTest">
              {{ micTesting ? `试音中… 剩余 ${micTestRemain}s` : "开始 5 秒麦克风试音" }}
            </button>
            <div class="meter" style="flex:1;height:8px;">
              <i :style="{ width: `${micTestLevel}%` }"></i>
            </div>
            <span class="muted-xs num">峰值 {{ micTestPeak }}%</span>
          </div>
          <div v-if="micTestStatus" class="muted-xs" :style="{ color: micTestPeak >= 6 ? 'var(--live)' : 'var(--danger)' }">
            {{ micTestStatus }}
          </div>
        </div>

        <div class="form-card" style="padding:14px;gap:10px;">
          <div style="display:flex;align-items:center;justify-content:space-between;">
            <b style="font-size:13px;">2. 阿里云百炼实时 ASR 通道与额度检测</b>
            <button class="btn-mini" :disabled="asrTesting" @click="runAsrSelfTest">
              {{ asrTesting ? "检测中…" : "测试 ASR 连通性" }}
            </button>
          </div>
          <div
            v-if="asrTestResult"
            class="muted-xs"
            :style="{ color: asrTestOk === true ? 'var(--live)' : asrTestOk === false ? 'var(--danger)' : 'var(--text-2)', lineHeight: '1.6', overflowWrap: 'anywhere' }"
          >
            {{ asrTestResult }}
          </div>
          <div v-else class="muted-xs">
            点击右上角「测试 ASR 连通性」可提前验证 API Key、模型名称与免费额度/计费状态，避免面试中途不出字。
          </div>
        </div>

        <div style="display:flex;justify-content:flex-end;gap:8px;">
          <button class="btn-mini" @click="listenTestModalOpen = false; activeTab = 'settings'; settingsSubTab = 'asr'">去语音设置</button>
          <button class="btn-primary-sm" style="padding:8px 16px;" @click="startListeningFromTest">
            检测完成 · 立即开始收听
          </button>
        </div>
      </div>
    </div>
  </div>

  <!-- 音频设备快选弹窗（适配耳机 + Mac + iPhone） -->
  <div v-if="audioDeviceModalOpen && config" class="modal-mask" @click.self="audioDeviceModalOpen = false">
    <div class="modal-box" style="max-width:480px;">
      <div class="modal-head">
        <b>拾音设备与双轨路由</b>
        <div style="display:flex;gap:6px;">
          <button class="btn-mini" @click="refreshAudioDevices(true)">刷新设备</button>
          <button class="btn-mini" @click="audioDeviceModalOpen = false">关闭</button>
        </div>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:14px;">
        <label class="field">
          <span>主麦克风（单麦模式 / 双轨面试官通道）</span>
          <select v-model="config.mic_device_id">
            <option value="">默认系统输入设备</option>
            <option v-for="d in audioDevices" :key="d.deviceId" :value="d.deviceId">{{ d.label }}</option>
          </select>
        </label>
        <label class="field">
          <span>对手/候选人通道（线上双轨模式）</span>
          <select v-model="config.secondary_device_id">
            <option value="display">{{ autoChannelLabel }}</option>
            <option v-for="d in audioDevices" :key="d.deviceId" :value="d.deviceId">设备：{{ d.label }}</option>
          </select>
        </label>
        <p class="muted-xs" style="line-height:1.6;">
          <template v-if="IS_MAC">
            <b>线上面试：</b>保持「自动」即可，直接采集本机播放的声音，戴耳机也能收到对方。首次使用需允许系统录音，收听期间请关闭音乐等其他声音。<br/>
          </template>
          <b>其他用法：</b><br/>
          • 虚拟声卡{{ IS_MAC ? "（macOS 低于 14.4 时使用）" : "" }}：系统输出用含 BlackHole 的多输出设备，对手通道选 BlackHole、主麦选耳机麦。<br/>
          • Mac + iPhone 组合：主麦选 Mac/耳机麦（面试官），对手通道选 iPhone 连续互通麦放桌上对准候选人，实现物理双轨零串音。
        </p>
        <button class="btn-primary-sm" style="padding:9px;" @click="handleSaveConfig(); audioDeviceModalOpen = false">保存设备路由</button>
      </div>
    </div>
  </div>

  <!-- 新建岗位弹窗 -->
  <div v-if="newPosModalOpen" class="modal-mask" @click.self="newPosModalOpen = false">
    <div class="modal-box" style="max-width:440px;">
      <div class="modal-head">
        <b>新建招聘岗位（树根节点）</b>
        <button class="btn-mini" @click="newPosModalOpen = false">取消</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:12px;">
        <label class="field">
          <span>岗位名称</span>
          <input v-model="newPosTitle" placeholder="例如：高级前端工程师 / AI 架构师" @keyup.enter="handleCreatePosition" />
        </label>
        <p class="muted-xs">创建后可直接粘贴 JD 或导入岗位文件，AI 自动拆解该岗位专属面试标准。</p>
        <button class="btn-primary-sm" style="padding:9px;" @click="handleCreatePosition">创建岗位</button>
      </div>
    </div>
  </div>

  <!-- 版本升级弹窗：收听中不弹出，避免打断面试 -->
  <div v-if="updateInfo && !listening && (updateModalOpen || updateInfo.required)" class="modal-mask">
    <div class="modal-box" style="max-width:520px;">
      <div class="modal-head">
        <b>{{ updateInfo.required ? "需要升级后继续使用" : "发现新版本" }} v{{ updateInfo.version }}</b>
        <button v-if="!updateInfo.required && updateProgress < 0" class="btn-mini" @click="updateModalOpen = false">以后再说</button>
      </div>
      <div style="padding:18px;display:flex;flex-direction:column;gap:14px;">
        <div class="muted-sm">当前版本 v{{ updateInfo.current }}。岗位、简历、录音和设置都会保留，安装后自动重启。</div>
        <pre v-if="updateInfo.notes" class="report-pre" style="max-height:260px;overflow:auto;">{{ updateInfo.notes }}</pre>
        <div v-if="updateProgress >= 0">
          <div class="meter" style="height:8px;"><i :style="{ width: `${updateProgress}%` }"></i></div>
          <div class="muted-xs" style="margin-top:6px;">{{ updateProgress >= 100 ? "正在安装，请稍候…" : `正在下载 ${updateProgress}%` }}</div>
        </div>
        <div v-if="updateError" style="color:var(--danger);font-size:12.5px;">{{ updateError }}</div>
        <div v-if="updateProgress < 0" style="display:flex;gap:8px;justify-content:flex-end;">
          <button class="btn-mini" @click="openReleasesPage().catch((e) => showToast(String(e)))">去网页下载</button>
          <button class="btn-primary-sm" @click="runUpdateInstall">{{ updateError ? "重试" : "立即升级" }}</button>
        </div>
      </div>
    </div>
  </div>

  <!-- 拖放文件全局提示浮条 -->
  <div v-if="dragOverWindow" class="drop-banner">
    <template v-if="dragHoverPosId">
      松开鼠标将简历导入岗位：<b>{{ positions.find((p) => p.id === dragHoverPosId)?.title }}</b>
    </template>
    <template v-else>
      松开鼠标：简历将导入当前岗位（<b>{{ currentPos?.title }}</b>），音频文件将关联当前候选人（<b>{{ currentCand?.name ?? "未选" }}</b>）
    </template>
  </div>

  <!-- 数据读写异常与恢复提示（常驻，避免一闪而过） -->
  <div v-if="storageError || storageNotice" class="storage-bar" :class="{ err: !!storageError }">
    <span>{{ storageError || storageNotice }}</span>
    <button v-if="!storageError" class="btn-tiny" @click="storageNotice = ''">知道了</button>
  </div>

  <div v-if="toast" class="toast">{{ toast }}</div>
</template>

<style scoped>
.desktop-shell { display: flex; height: 100vh; background: var(--bg); color: var(--text-1); }
.sidebar {
  width: 228px; background: var(--surface-2); border-right: 1px solid var(--border);
  display: flex; flex-direction: column; padding: 16px 12px; flex-shrink: 0;
}
.brand-row { display: flex; align-items: center; justify-content: space-between; padding: 2px 6px 14px; gap: 6px; }
.brand-title { font-size: 13.5px; font-weight: 700; white-space: nowrap; }
.brand-ver { font-size: 11px; color: var(--text-3); font-family: var(--mono); }
.nav-group-label { font-size: 11px; font-weight: 600; color: var(--text-3); padding: 8px 10px 6px; letter-spacing: 0.04em; }
.cand-list { display: flex; flex-direction: column; gap: 2px; overflow-y: auto; max-height: 40vh; }
.nav-item {
  display: flex; align-items: center; justify-content: space-between;
  padding: 8px 10px; border-radius: 8px; color: var(--text-2); font-size: 13px; font-weight: 500;
  cursor: pointer; transition: all 120ms ease;
}
.nav-item:hover { background: var(--border); color: var(--text-1); }
.nav-item.active { background: var(--surface); color: var(--text-1); font-weight: 600; box-shadow: var(--shadow-card); }
.tier-pill, .cli-count {
  font-size: 11px; font-weight: 600; padding: 1px 6px; border-radius: 6px;
  background: var(--brand-soft); color: var(--brand);
}
.sidebar-foot { margin-top: auto; padding-top: 12px; border-top: 1px solid var(--border); display: flex; flex-direction: column; gap: 8px; }
.foot-row { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; }
.btn-dashed {
  width: 100%; padding: 8px; border-radius: 8px; border: 1px dashed var(--border-strong);
  background: transparent; color: var(--text-2); font-size: 12.5px; cursor: pointer;
}
.btn-dashed:hover { background: var(--surface); color: var(--text-1); }

.main-wrap { flex: 1; display: flex; flex-direction: column; min-width: 0; background: var(--surface); }
.topbar {
  min-height: 56px; padding: 8px 22px; border-bottom: 1px solid var(--border);
  display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap;
}
.top-name { font-size: 15.5px; font-weight: 700; margin-right: 10px; }
.top-meta { font-size: 12.5px; color: var(--text-3); }
.top-right { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.mode-seg {
  display: inline-flex; background: var(--bg); border: 1px solid var(--border);
  border-radius: 7px; padding: 2px;
}
.mode-seg button {
  border: none; background: transparent; color: var(--text-2); font-size: 11.5px; font-weight: 500;
  padding: 3px 9px; border-radius: 5px; cursor: pointer;
}
.mode-seg button.active { background: var(--surface); color: var(--text-1); font-weight: 600; box-shadow: var(--shadow-card); }
.mode-seg button:disabled { opacity: 0.6; cursor: not-allowed; }
.vp-box {
  background: var(--bg); border: 1px solid var(--border); border-radius: 9px; padding: 8px;
  display: flex; flex-direction: column; gap: 6px;
}
.vp-head { display: flex; justify-content: space-between; align-items: center; font-size: 11.5px; color: var(--text-2); }
.vp-tag { font-size: 10.5px; color: var(--text-3); }
.vp-tag.on { color: var(--live); font-weight: 600; }
.meter { width: 54px; height: 6px; border-radius: 99px; background: var(--surface-2); overflow: hidden; }
.meter i { display: block; height: 100%; background: var(--live); transition: width 80ms linear; }

.live-pill {
  display: inline-flex; align-items: center; gap: 6px; padding: 5px 12px; border-radius: 999px;
  background: var(--surface-2); color: var(--text-2); font-size: 12px; font-weight: 600; cursor: pointer;
}
.live-pill.active { background: var(--live-soft); color: var(--live); }
.live-dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; }

.cockpit-grid { flex: 1; display: grid; grid-template-columns: minmax(0, 1fr) 292px; min-height: 0; }
.doc-pane {
  padding: 14px 22px; overflow: hidden; display: flex; flex-direction: column; gap: 12px; min-height: 0;
}
.doc-top-cards {
  flex-shrink: 0; max-height: 48%; overflow-y: auto; display: flex; flex-direction: column; gap: 10px;
}
.cheat-strip.collapsed { padding: 9px 14px; gap: 0; }
.focus-card.collapsed { padding: 10px 14px; }
.collapse-btn {
  width: 20px; height: 20px; border-radius: 5px; border: 1px solid var(--border);
  background: var(--surface); color: var(--text-2); font-size: 11px; line-height: 1;
  display: inline-grid; place-items: center; cursor: pointer; flex-shrink: 0;
}
.collapse-btn:hover { border-color: var(--brand); color: var(--brand); }
.focus-collapsed-preview {
  color: var(--text-1); font-weight: 500; font-size: 12.5px; margin-left: 4px;
}
.live-stream-panel {
  flex: 1; min-height: 200px; display: flex; flex-direction: column;
  background: var(--bg); border: 1px solid var(--border); border-radius: 12px; overflow: hidden;
}
.live-stream-head {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 9px 14px; border-bottom: 1px solid var(--border); background: var(--surface-2); flex-shrink: 0;
}
.transcript-scroll {
  flex: 1; overflow-y: auto; padding: 14px 16px; min-height: 0;
}
.transcript-empty {
  padding: 26px 14px; text-align: center; font-size: 12.5px; color: var(--text-3); line-height: 1.7;
}
.live-caption-dock {
  display: flex; align-items: center; gap: 12px; padding: 9px 14px;
  border-top: 1px solid var(--border); background: var(--surface-2); flex-shrink: 0;
}
.live-caption-dock.active { border-top-color: color-mix(in srgb, var(--live) 45%, var(--border)); }
.live-caption-dock.hasText { background: var(--brand-soft); }
.caption-left {
  display: inline-flex; align-items: center; gap: 6px; flex-shrink: 0; color: var(--text-3); font-size: 11.5px; font-weight: 600;
}
.live-caption-dock.active .caption-left { color: var(--live); }
.caption-tag { white-space: nowrap; }
.caption-text {
  flex: 1; min-width: 0; font-size: 13px; color: var(--text-1); line-height: 1.5; overflow-wrap: anywhere;
}
.live-caption-dock.hasText .caption-text { color: var(--brand); font-weight: 500; }
.auto-state-pill {
  display: inline-flex; align-items: center; gap: 5px; padding: 2px 9px; border-radius: 999px;
  border: 1px solid var(--border); background: var(--surface); color: var(--text-3);
  font-size: 11px; font-weight: 600; cursor: pointer;
}
.auto-state-pill.ok { border-color: color-mix(in srgb, var(--live) 45%, var(--border)); color: var(--live); }
.auto-state-pill.running { border-color: var(--brand); background: var(--brand-soft); color: var(--brand); }
.auto-state-pill.err { border-color: var(--danger); background: var(--danger-soft); color: var(--danger); }
.session-bar {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 6px 12px; font-size: 12px; border-top: 1px solid var(--border);
  background: var(--brand-soft); color: var(--text-1);
}
.auto-err-bar {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 6px 14px; background: var(--danger-soft); color: var(--danger); font-size: 12px;
  border-top: 1px solid color-mix(in srgb, var(--danger) 30%, var(--border)); flex-shrink: 0;
}
@keyframes livePulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.35; } }
.live-dot.pulse { animation: livePulse 1.3s ease-in-out infinite; }
.cheat-strip {
  display: flex; flex-direction: column; gap: 10px;
  background: var(--bg); border: 1px solid var(--border); border-radius: 12px; padding: 14px 16px;
}
.cheat-head {
  display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;
}
.cheat-title {
  display: inline-flex; align-items: center; gap: 8px; font-size: 13px; font-weight: 600; color: var(--text-1);
}
.cheat-actions { display: inline-flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.cheat-summary {
  font-size: 13px; line-height: 1.72; color: var(--text-2); letter-spacing: 0.01em; margin: 0;
}
.cheat-focus-row { display: flex; flex-wrap: wrap; gap: 6px; padding-top: 2px; }
.focus-chip {
  font-size: 11.5px; color: var(--text-2); background: var(--surface);
  border: 1px solid var(--border); border-radius: 99px; padding: 2px 9px;
}
.focus-card {
  background: var(--bg); border: 1px solid var(--border); border-radius: 14px;
  padding: 18px 20px; box-shadow: var(--shadow-card);
}
.focus-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }
.auto-chk { font-size: 12px; color: var(--text-3); display: inline-flex; align-items: center; gap: 4px; cursor: pointer; }
.eyebrow { font-size: 11.5px; font-weight: 600; color: var(--brand); }
.eyebrow.warn { color: var(--warn); }
.focus-q { font-size: 16.5px; font-weight: 600; line-height: 1.55; color: var(--text-1); }
.link-btn { border: none; background: transparent; color: var(--brand); font-size: 12px; font-weight: 600; cursor: pointer; }
.muted-sm { font-size: 12.5px; color: var(--text-2); }
.muted-xs { font-size: 11.5px; color: var(--text-3); }

.section-head { display: flex; align-items: center; justify-content: space-between; margin-bottom: 12px; }
.section-cap { font-size: 12px; font-weight: 600; color: var(--text-3); margin-bottom: 12px; }
.partial-bar {
  background: var(--brand-soft); color: var(--brand); padding: 8px 12px; border-radius: 8px;
  font-size: 13px; margin-bottom: 12px;
}
.talk-row { display: grid; grid-template-columns: 58px minmax(0, 1fr); gap: 14px; margin-bottom: 14px; }
.talk-role { font-size: 12px; font-weight: 600; color: var(--text-3); cursor: pointer; padding-top: 2px; }
.talk-role.cand { color: var(--brand); }
.talk-text { font-size: 14px; line-height: 1.68; color: var(--text-1); overflow-wrap: anywhere; }
.audio-tag {
  display: inline-block; margin-left: 6px; font-size: 11px; padding: 1px 7px; border-radius: 99px;
  background: var(--live-soft); color: var(--live);
}
.talk-ts { display: block; font-size: 11px; color: var(--text-3); font-family: var(--mono); }
.quick-input { display: flex; gap: 8px; margin-top: 12px; }
.quick-input input {
  flex: 1; background: var(--bg); border: 1px solid var(--border); border-radius: 8px;
  padding: 8px 12px; color: var(--text-1); font-size: 13px; outline: none;
}

.inspector {
  background: var(--bg); border-left: 1px solid var(--border); padding: 18px;
  overflow-y: auto; display: flex; flex-direction: column; gap: 18px;
}
.score-head { display: flex; align-items: baseline; justify-content: space-between; }
.score-big { font-size: 32px; font-weight: 700; }
.verdict-pill {
  font-size: 12px; font-weight: 600; padding: 2px 10px; border-radius: 99px;
  background: var(--live-soft); color: var(--live);
}
.metric-list { display: flex; flex-direction: column; gap: 10px; }
.metric-top { display: flex; justify-content: space-between; font-size: 12.5px; margin-bottom: 4px; color: var(--text-2); }
.metric-top b { color: var(--text-1); }
.dim-weight-tag { color: var(--text-3); font-size: 11px; }
.bar { height: 4px; border-radius: 99px; background: var(--border); overflow: hidden; }
.bar i { display: block; height: 100%; background: var(--text-1); border-radius: 99px; }

.page-pad { padding: 24px 30px; overflow-y: auto; flex: 1; }
.page-head-row { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; margin-bottom: 16px; }
.page-h2 { font-size: 20px; font-weight: 700; margin-bottom: 4px; }
.test-banner {
  background: var(--brand-soft); color: var(--brand); border: 1px solid var(--border);
  border-radius: 10px; padding: 10px 14px; font-size: 12.5px; margin-bottom: 14px; overflow-wrap: anywhere;
}
.table-box { background: var(--bg); border: 1px solid var(--border); border-radius: 12px; overflow-x: auto; }
th { white-space: nowrap; }
table { width: 100%; border-collapse: collapse; font-size: 13px; }
th, td { padding: 12px 14px; text-align: left; border-bottom: 1px solid var(--border); }
th { color: var(--text-3); font-size: 12px; }

.cli-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 10px; }
.cli-card { background: var(--bg); border: 1px solid var(--border); border-radius: 12px; padding: 12px 14px; }
.cli-card.ok { border-color: var(--border-strong); }
.cli-top { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin-bottom: 4px; }
.cli-name { font-weight: 600; font-size: 13px; display: inline-flex; align-items: center; gap: 7px; }
.status-dot { width: 8px; height: 8px; border-radius: 50%; background: var(--text-3); display: inline-block; }
.status-dot.on { background: var(--live); }
.cli-meta { font-size: 11.5px; color: var(--text-3); overflow-wrap: anywhere; }

.form-card {
  background: var(--bg); border: 1px solid var(--border); border-radius: 14px; padding: 18px 20px;
  display: flex; flex-direction: column; gap: 14px;
}
.grid-2 { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px; }
.field { display: flex; flex-direction: column; gap: 6px; font-size: 12.5px; color: var(--text-2); }
.field input, .field textarea, .field select {
  background: var(--surface); border: 1px solid var(--border); border-radius: 8px;
  padding: 8px 10px; color: var(--text-1); font-family: inherit; font-size: 13px; outline: none;
}

.btn-mini {
  padding: 5px 10px; border-radius: 7px; border: 1px solid var(--border); background: var(--surface);
  color: var(--text-1); font-size: 12px; font-weight: 500; cursor: pointer;
}
.btn-mini:hover:not(:disabled) { border-color: var(--border-strong); }
.btn-mini:disabled, .btn-primary-sm:disabled { opacity: 0.55; cursor: not-allowed; }
.btn-primary-sm {
  padding: 6px 14px; border-radius: 8px; border: none; background: var(--brand);
  color: #ffffff; font-size: 12.5px; font-weight: 600; cursor: pointer;
}

.hud-shell {
  height: 100vh; background: var(--bg); color: var(--text-1);
  padding: 16px; display: flex; flex-direction: column; gap: 12px;
}
.hud-top { display: flex; align-items: center; justify-content: space-between; }
.hud-name { font-weight: 700; font-size: 14px; color: var(--text-1); }
.hud-top-right { display: flex; align-items: center; gap: 8px; }
.hud-card {
  background: var(--surface); border: 1px solid var(--border); border-radius: 14px;
  padding: 14px 16px; box-shadow: var(--shadow-card);
}
.hud-q { font-size: 15px; font-weight: 600; line-height: 1.5; margin: 6px 0 8px; color: var(--text-1); }
.hud-actions { display: flex; gap: 8px; margin-top: 12px; }
.hud-sub {
  margin-top: auto; background: var(--surface-2); border-radius: 12px; padding: 12px;
  font-size: 12.5px; color: var(--text-2); line-height: 1.5;
}

.modal-mask {
  position: fixed; inset: 0; background: rgba(0, 0, 0, 0.55);
  display: flex; align-items: center; justify-content: center; padding: 28px; z-index: 60;
}
.modal-box {
  width: 100%; max-width: 780px; max-height: 85vh; background: var(--surface); color: var(--text-1);
  border: 1px solid var(--border); border-radius: 16px; display: flex; flex-direction: column; overflow: hidden;
  box-shadow: var(--shadow-card);
}
.modal-head {
  padding: 14px 18px; border-bottom: 1px solid var(--border);
  display: flex; align-items: center; justify-content: space-between;
}
.report-pre {
  flex: 1; overflow-y: auto; padding: 18px 22px; margin: 0; white-space: pre-wrap;
  font-family: var(--font); font-size: 13.5px; line-height: 1.7; color: var(--text-1);
}
.storage-bar {
  position: fixed; top: 10px; left: 50%; transform: translateX(-50%); z-index: 120;
  max-width: min(860px, calc(100vw - 32px)); display: flex; align-items: center; gap: 10px;
  padding: 8px 14px; border-radius: 8px; font-size: 12.5px; word-break: break-all;
  background: var(--surface); color: var(--text-1); border: 1px solid var(--border-strong);
}
.storage-bar.err { border-color: var(--danger); color: var(--danger); }
.toast {
  position: fixed; bottom: 20px; right: 24px; background: var(--text-1); color: var(--surface);
  padding: 9px 16px; border-radius: 10px; font-size: 12.5px; font-weight: 500; box-shadow: var(--shadow-card); z-index: 70;
}
.tree-head { display: flex; align-items: center; justify-content: space-between; padding: 6px 4px 6px 8px; }
.btn-tiny {
  border: 1px solid var(--border); background: var(--surface); color: var(--brand);
  font-size: 11px; font-weight: 600; padding: 2px 7px; border-radius: 6px; cursor: pointer;
}
.tree-list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 4px; min-height: 0; }
.tree-node { display: flex; flex-direction: column; gap: 2px; }
.tree-pos-row {
  display: flex; align-items: center; gap: 4px; padding: 6px 6px; border-radius: 8px;
  cursor: pointer; color: var(--text-1); font-size: 12.5px; font-weight: 600;
}
.tree-pos-row:hover { background: var(--border); }
.tree-pos-row.active { background: var(--surface); box-shadow: var(--shadow-card); }
.tree-toggle {
  border: none; background: transparent; color: var(--text-3); cursor: pointer;
  width: 16px; font-size: 12px; flex-shrink: 0;
}
.tree-pos-title { flex: 1; min-width: 0; }
.tree-pos-actions { display: inline-flex; gap: 3px; flex-shrink: 0; }
.tree-icon {
  border: 1px solid var(--border); background: var(--bg); color: var(--text-2);
  font-size: 10.5px; padding: 1px 5px; border-radius: 5px; cursor: pointer;
}
.tree-icon:hover { color: var(--brand); border-color: var(--brand); }
.tree-icon.danger:hover { color: var(--danger); border-color: var(--danger); }
.tree-child-right { display: inline-flex; align-items: center; gap: 4px; flex-shrink: 0; }
.tree-child-ops { display: none; gap: 2px; }
.tree-child:hover .tree-child-ops, .tree-child.active .tree-child-ops { display: inline-flex; }
.tree-child:hover .tier-pill { display: none; }
.tier-pill.parsing { background: var(--warn-soft); color: var(--warn); animation: pulse-txt 1.2s ease-in-out infinite; }
.tier-pill.pending { background: var(--surface-2); color: var(--text-3); }
.tier-pill.err { background: var(--danger-soft); color: var(--danger); }
@keyframes pulse-txt { 0%, 100% { opacity: 1; } 50% { opacity: 0.45; } }
.rubric-split { flex: 1; display: grid; grid-template-columns: 270px minmax(0, 1fr); min-height: 0; }
.pos-mgr-list {
  background: var(--bg); border-right: 1px solid var(--border); padding: 18px 14px;
  display: flex; flex-direction: column; overflow-y: auto;
}
.pos-cards { display: flex; flex-direction: column; gap: 8px; }
.pos-mgr-card {
  background: var(--surface); border: 1px solid var(--border); border-radius: 10px;
  padding: 10px 12px; cursor: pointer; display: flex; flex-direction: column; gap: 5px;
}
.pos-mgr-card:hover { border-color: var(--border-strong); }
.pos-mgr-card.active { border-color: var(--brand); box-shadow: var(--shadow-card); }
.pos-mgr-top { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 13px; }
.rubric-detail { padding: 22px 28px; overflow-y: auto; }
.sub-tabs {
  display: inline-flex; background: var(--bg); border: 1px solid var(--border);
  border-radius: 9px; padding: 3px; gap: 4px; margin-bottom: 18px;
}
.sub-tabs button {
  border: none; background: transparent; color: var(--text-2); font-size: 13px; font-weight: 500;
  padding: 6px 14px; border-radius: 7px; cursor: pointer;
}
.sub-tabs button.active { background: var(--surface); color: var(--text-1); font-weight: 600; box-shadow: var(--shadow-card); }
.brand-left { display: inline-flex; align-items: center; gap: 7px; }
.brand-logo { color: var(--brand); flex-shrink: 0; }
.search-wrap {
  display: flex; align-items: center; gap: 6px; background: var(--surface);
  border: 1px solid var(--border); border-radius: 7px; padding: 5px 8px; margin-bottom: 6px;
}
.ic-muted { color: var(--text-3); flex-shrink: 0; }
.side-search-in {
  flex: 1; border: none; background: transparent; color: var(--text-1); font-size: 12px; outline: none; min-width: 0;
}
.ic-tree { color: var(--brand); flex-shrink: 0; opacity: 0.9; }
.ic-file { color: var(--text-3); flex-shrink: 0; }
.tree-child-name { display: inline-flex; align-items: center; gap: 6px; min-width: 0; flex: 1 0 0; }
.nav-left { display: inline-flex; align-items: center; gap: 8px; min-width: 0; }
.sidebar-dock {
  margin-top: auto; padding-top: 10px; border-top: 1px solid var(--border);
  display: flex; align-items: center; justify-content: space-between; gap: 6px;
}
.dock-vp {
  display: inline-flex; align-items: center; gap: 6px; height: 30px; padding: 0 10px;
  border-radius: 999px; border: 1px solid var(--border); background: var(--surface);
  color: var(--text-2); font-size: 11.5px; font-weight: 500; cursor: pointer;
}
.dock-vp:hover:not(:disabled) { border-color: var(--border-strong); color: var(--text-1); }
.dock-vp.on { border-color: var(--live); color: var(--live); }
.dock-icons { display: inline-flex; align-items: center; gap: 4px; }
.dock-btn {
  width: 30px; height: 30px; border-radius: 8px; border: 1px solid transparent;
  background: transparent; color: var(--text-2); display: grid; place-items: center; cursor: pointer;
}
.dock-btn:hover { background: var(--surface); border-color: var(--border); color: var(--text-1); }
.btn-icon-text {
  display: inline-flex; align-items: center; gap: 5px; padding: 5px 9px; border-radius: 7px;
  border: 1px solid var(--border); background: var(--surface); color: var(--text-1);
  font-size: 12px; font-weight: 500; cursor: pointer;
}
.btn-icon-text:hover:not(:disabled) { border-color: var(--border-strong); }
.btn-icon-text:disabled { opacity: 0.55; cursor: not-allowed; }
.tree-node.drop-target, .pos-mgr-card.drop-target {
  outline: 2px dashed var(--brand); outline-offset: 2px; border-radius: 10px; background: var(--brand-soft);
}
.drop-banner {
  position: fixed; top: 14px; left: 50%; transform: translateX(-50%);
  background: var(--brand); color: #ffffff; padding: 8px 18px; border-radius: 999px;
  font-size: 12.5px; box-shadow: var(--shadow-card); z-index: 80; pointer-events: none;
}
.q-kind-tag {
  font-size: 10.5px; font-weight: 700; padding: 1px 6px; border-radius: 5px;
}
.q-kind-tag.deep { background: var(--brand-soft); color: var(--brand); }
.q-kind-tag.blind { background: var(--warn-soft); color: var(--warn); }
.watch-for-line {
  margin-top: 8px; padding: 6px 10px; border-radius: 8px;
  background: var(--surface); border: 1px solid var(--border);
  font-size: 12px; color: var(--text-2); line-height: 1.5;
}
.backup-strip {
  margin-top: 10px; padding-top: 10px; border-top: 1px solid var(--border);
  display: flex; align-items: center; gap: 6px; flex-wrap: wrap;
}
.backup-chip {
  max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  border: 1px solid var(--border); background: var(--surface); color: var(--text-2);
  font-size: 11.5px; padding: 3px 9px; border-radius: 99px; cursor: pointer;
}
.backup-chip:hover { border-color: var(--brand); color: var(--brand); }
.rubric-bar {
  margin-top: 10px; padding-top: 8px; border-top: 1px dashed var(--border);
  display: flex; align-items: center; justify-content: space-between;
}
.rubric-check-list {
  margin-top: 8px; display: flex; flex-direction: column; gap: 6px;
}
.rubric-check-row {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  font-size: 12px; color: var(--text-2);
}
.line-through { text-decoration: line-through; opacity: 0.6; }
.strategy-list { display: flex; flex-direction: column; gap: 10px; }
.strategy-item {
  display: flex; align-items: flex-start; gap: 10px; padding: 10px 12px;
  background: var(--surface); border: 1px solid var(--border); border-radius: 10px; cursor: pointer;
}
.strategy-item b { font-size: 13px; color: var(--text-1); display: block; margin-bottom: 2px; }
.shortcut-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 6px; }
kbd {
  background: var(--surface); border: 1px solid var(--border-strong); border-radius: 5px;
  padding: 1px 6px; font-family: var(--mono); font-size: 11px; color: var(--text-1);
}
.focus-chip.warn-chip { background: var(--warn-soft); color: var(--warn); border-color: transparent; }
.trail-box {
  font-size: 12px; color: var(--brand); background: var(--brand-soft);
  padding: 6px 10px; border-radius: 8px; margin-top: -10px;
}
.veto-box {
  background: var(--surface); border: 1px solid var(--border); border-radius: 10px; padding: 10px 12px;
  display: flex; flex-direction: column; gap: 6px;
}
.veto-row {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
  font-size: 12px; color: var(--text-2); cursor: pointer;
}
.veto-pill {
  font-size: 10.5px; font-weight: 600; padding: 1px 7px; border-radius: 99px; flex-shrink: 0;
  background: var(--surface-2); color: var(--text-3);
}
.veto-pill.pass { background: var(--live-soft); color: var(--live); }
.veto-pill.fail { background: var(--danger-soft); color: var(--danger); }
.resume-editor {
  flex: 1; min-height: 360px; border: none; outline: none; resize: none;
  padding: 16px 20px; background: var(--surface); color: var(--text-1);
  font-family: var(--font); font-size: 13px; line-height: 1.7;
}
.tree-children {
  margin-left: 14px; padding-left: 8px; border-left: 1px solid var(--border);
  display: flex; flex-direction: column; gap: 2px;
}
.tree-child {
  display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 3px 6px;
  padding: 6px 8px; border-radius: 7px; font-size: 12.5px; color: var(--text-2); cursor: pointer;
}
.tree-child:hover { background: var(--border); color: var(--text-1); }
.tree-child.active { background: var(--brand-soft); color: var(--brand); font-weight: 600; }
.tree-empty { font-size: 11.5px; color: var(--text-3); padding: 4px 8px; }
.side-search {
  width: 100%; background: var(--surface); border: 1px solid var(--border); border-radius: 7px;
  padding: 6px 9px; color: var(--text-1); font-size: 12px; outline: none; margin-bottom: 6px;
}
.score-slider { width: 100%; accent-color: var(--brand); cursor: pointer; }
.jd-input {
  width: 100%; background: var(--surface); border: 1px solid var(--border); border-radius: 8px;
  padding: 10px 12px; color: var(--text-1); font-family: inherit; font-size: 13px; outline: none; resize: vertical;
}
.truncate { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.jj-status-pill {
  display: inline-flex; align-items: center; gap: 5px;
  padding: 2px 9px; border-radius: 999px; border: 1px solid var(--border);
  background: var(--surface); color: var(--text-3); font-size: 11px; font-weight: 600; cursor: pointer;
}
.jj-status-pill:hover { border-color: var(--border-strong); color: var(--text-1); }
.jj-status-pill.on { border-color: var(--live); background: var(--live-soft); color: var(--live); }
.v2-badge {
  font-size: 10px; font-weight: 700; padding: 0 5px; border-radius: 4px;
  background: var(--brand-soft); color: var(--brand); flex-shrink: 0; line-height: 1.5;
}
.score-big.unrated { font-size: 24px; color: var(--text-3); }
.metric-top b.unrated { color: var(--text-3); font-weight: 500; }
.score-source-pill {
  font-size: 10.5px; color: var(--text-3); background: var(--surface);
  border: 1px solid var(--border); padding: 1px 7px; border-radius: 99px; width: fit-content;
}
.dim-note {
  font-size: 11px; color: var(--text-3); line-height: 1.4; margin-top: 2px;
}
.jj-dims-box {
  background: var(--surface); border: 1px solid var(--border); border-radius: 10px;
  padding: 10px 12px; display: flex; flex-direction: column; gap: 8px;
}
.jj-dim-row { display: flex; flex-direction: column; gap: 3px; }
.jj-dim-bar {
  height: 5px; background: var(--surface-2); border-radius: 99px; overflow: hidden;
}
.jj-dim-bar i {
  display: block; height: 100%; background: var(--brand); border-radius: 99px;
}
.jj-cap-section { padding-top: 12px; border-top: 1px solid var(--border); }
.jj-cap-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
.jj-cap-card {
  padding: 9px 11px; border-radius: 9px; border: 1px solid var(--border);
  background: var(--surface); display: flex; flex-direction: column; gap: 4px;
}
.jj-cap-card.ok { border-color: color-mix(in srgb, var(--live) 35%, var(--border)); }
.jj-cap-head { display: flex; align-items: center; gap: 6px; font-size: 12.5px; color: var(--text-1); }
.delta-box {
  font-size: 12px; color: var(--text-2); background: var(--surface); border: 1px solid var(--border);
  padding: 6px 10px; border-radius: 8px; margin-top: -10px;
  display: flex; align-items: center; gap: 5px; flex-wrap: wrap;
}
.delta-tag {
  margin-left: auto; font-weight: 700; padding: 0 6px; border-radius: 99px; font-size: 11px;
  background: var(--surface-2); color: var(--text-2);
}
.delta-box.up .delta-tag { background: var(--live-soft); color: var(--live); }
.delta-box.down .delta-tag { background: var(--danger-soft); color: var(--danger); }
.script-card {
  background: var(--surface); border: 1px dashed var(--border-strong); border-radius: 9px; padding: 10px 12px;
}
.vp-list { display: flex; flex-direction: column; gap: 6px; }
.vp-item {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 8px 12px; border-radius: 9px; background: var(--bg); border: 1px solid var(--border);
  font-size: 13px;
}
.vp-rename-in {
  flex: 1; background: var(--surface); border: 1px solid var(--brand); border-radius: 6px;
  padding: 4px 8px; color: var(--text-1); font-size: 13px; outline: none;
}
</style>
