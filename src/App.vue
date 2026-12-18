<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import {
  detectLocalClis,
  exportCandidateMarkdown,
  loadCandidates,
  loadConfig,
  loadRubric,
  pickAndImportResumePdf,
  resetConfig,
  saveCandidates,
  saveConfig,
  saveRubric,
  setHudMode,
} from "./api";
import type { AppConfig, Candidate, CliToolStatus, Rubric } from "./types";

type TabId = "cockpit" | "leaderboard" | "rubric" | "settings";

const activeTab = ref<TabId>("cockpit");
const hudMode = ref(false);
const listening = ref(false);
const toast = ref("");

const candidates = ref<Candidate[]>([]);
const selectedId = ref<string>("");
const rubric = ref<Rubric | null>(null);
const rubricQuestionsText = ref("");
const config = ref<AppConfig | null>(null);
const cliTools = ref<CliToolStatus[]>([]);
const detectingCli = ref(false);
const newNoteText = ref("");

const currentCand = computed(() =>
  candidates.value.find((c) => c.id === selectedId.value) ?? candidates.value[0] ?? null
);

const activeQuestion = computed(() => {
  const qs = currentCand.value?.next_questions ?? [];
  return qs.find((q) => !q.asked) ?? qs[0] ?? null;
});

function showToast(msg: string) {
  toast.value = msg;
  setTimeout(() => {
    if (toast.value === msg) toast.value = "";
  }, 2600);
}

function avgScore(c: Candidate): string {
  const s = c.scores;
  return (
    (s.tech_base.score +
      s.ai_leverage.score +
      s.coachable.score +
      s.grit.score +
      s.fde_pm.score) /
    5
  ).toFixed(1);
}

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

function pickCliAsBackend(tool: CliToolStatus) {
  if (!config.value || tool.category !== "ai_cli") return;
  config.value.analyzer_backend = tool.id;
  if (tool.path) {
    config.value.custom_cli_path = tool.path;
  }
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
  showToast("已恢复默认配置");
}

async function handleSaveRubric() {
  if (!rubric.value) return;
  rubric.value.custom_questions = rubricQuestionsText.value
    .split("\n")
    .map((s) => s.trim())
    .filter(Boolean);
  rubric.value = await saveRubric(rubric.value);
  showToast("岗位标准 Rubric 已保存");
}

async function handleImportPdf() {
  try {
    const added = await pickAndImportResumePdf();
    if (added) {
      candidates.value.unshift(added);
      selectedId.value = added.id;
      showToast(`已导入候选人：${added.name}`);
    } else {
      showToast("请在桌面端窗口中选择本地 PDF 简历");
    }
  } catch (e) {
    showToast(`导入失败：${String(e)}`);
  }
}

async function markAsked() {
  if (!activeQuestion.value) return;
  activeQuestion.value.asked = true;
  await saveCandidates(candidates.value);
}

async function toggleRole(uttId: string) {
  if (!currentCand.value) return;
  const u = currentCand.value.utterances.find((x) => x.id === uttId);
  if (u) {
    u.role = u.role === "interviewer" ? "candidate" : "interviewer";
    await saveCandidates(candidates.value);
  }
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
  await saveCandidates(candidates.value);
}

async function handleExportMd() {
  if (!currentCand.value) return;
  const md = await exportCandidateMarkdown(currentCand.value);
  await navigator.clipboard?.writeText(md).catch(() => {});
  showToast("Markdown 面试纪要已复制到剪贴板");
}

onMounted(async () => {
  const [cfg, rub, cands, clis] = await Promise.all([
    loadConfig(),
    loadRubric(),
    loadCandidates(),
    detectLocalClis(),
  ]);
  config.value = cfg;
  applyTheme(cfg.theme);
  rubric.value = rub;
  rubricQuestionsText.value = rub.custom_questions.join("\n");
  candidates.value = cands;
  selectedId.value = cands[0]?.id ?? "";
  cliTools.value = clis;
});
</script>

<template>
  <!-- 伴随浮窗模式（HUD） -->
  <div v-if="hudMode" class="hud-shell">
    <div class="hud-top">
      <span class="hud-name">{{ currentCand?.name ?? "未选择候选人" }} · {{ currentCand?.tier }}</span>
      <div class="hud-top-right">
        <span class="live-pill" :class="{ active: listening }" @click="listening = !listening">
          <span class="live-dot"></span>{{ listening ? "收听中" : "待机" }}
        </span>
        <button class="btn-mini" @click="toggleHud">展开工作台</button>
      </div>
    </div>

    <div v-if="activeQuestion" class="hud-card">
      <div class="eyebrow">{{ activeQuestion.category }}</div>
      <div class="hud-q">「{{ activeQuestion.question }}」</div>
      <div class="muted-sm">测：{{ activeQuestion.why }}</div>
      <div class="hud-actions">
        <button class="btn-primary-sm" @click="markAsked">已问 · 下一条</button>
        <button class="btn-mini" @click="activeTab = 'settings'; toggleHud()">引擎设置</button>
      </div>
    </div>

    <div v-if="currentCand?.signals.length" class="hud-card">
      <div class="eyebrow warn">● 雷达提醒</div>
      <div class="muted-sm">{{ currentCand.signals[currentCand.signals.length - 1].detail }}</div>
    </div>

    <div class="hud-sub">
      <template v-if="currentCand?.utterances.length">
        <b>{{ currentCand.utterances[currentCand.utterances.length - 1].role === "interviewer" ? "面试官" : currentCand.name }}：</b>
        {{ currentCand.utterances[currentCand.utterances.length - 1].text }}
      </template>
      <template v-else>等待实时对话输入…</template>
    </div>
  </div>

  <!-- 完整工作台模式 -->
  <div v-else class="desktop-shell">
    <!-- 左侧极简边栏 -->
    <aside class="sidebar">
      <div class="brand-row">
        <span class="brand-title">Interview Copilot</span>
        <span class="brand-ver">v0.1</span>
      </div>

      <div class="nav-group-label">今日候选人 ({{ candidates.length }})</div>
      <div class="cand-list">
        <div
          v-for="c in candidates"
          :key="c.id"
          class="nav-item"
          :class="{ active: activeTab === 'cockpit' && currentCand?.id === c.id }"
          @click="selectedId = c.id; activeTab = 'cockpit'"
        >
          <span class="truncate">{{ c.name }}</span>
          <span class="tier-pill num">{{ c.tier }}</span>
        </div>
      </div>

      <div class="nav-group-label" style="margin-top: 14px;">工作区</div>
      <div class="nav-item" :class="{ active: activeTab === 'leaderboard' }" @click="activeTab = 'leaderboard'">
        <span>横向对比总榜</span>
      </div>
      <div class="nav-item" :class="{ active: activeTab === 'rubric' }" @click="activeTab = 'rubric'">
        <span>岗位标准 Rubric</span>
      </div>
      <div class="nav-item" :class="{ active: activeTab === 'settings' }" @click="activeTab = 'settings'">
        <span>模型与本地 CLI</span>
        <span class="cli-count num">{{ cliTools.filter(t => t.available && t.category === 'ai_cli').length }}</span>
      </div>

      <div class="sidebar-foot">
        <button class="btn-dashed" @click="handleImportPdf">+ 导入 PDF 简历</button>
        <div class="foot-row">
          <button class="btn-mini" @click="toggleHud">伴随浮窗</button>
          <button class="btn-mini" @click="toggleTheme">{{ config?.theme === "dark" ? "浅色" : "深色" }}</button>
        </div>
      </div>
    </aside>

    <!-- 右侧主内容 -->
    <div class="main-wrap">
      <!-- 视图 1：面试驾驶舱 -->
      <template v-if="activeTab === 'cockpit' && currentCand">
        <header class="topbar">
          <div>
            <span class="top-name">{{ currentCand.name }}</span>
            <span class="top-meta">{{ currentCand.role_tag }} · {{ currentCand.slot }}</span>
          </div>
          <div class="top-right">
            <span class="live-pill" :class="{ active: listening }" @click="listening = !listening">
              <span class="live-dot"></span>{{ listening ? "停止收听" : "开始收听" }}
            </span>
            <button class="btn-mini" @click="handleExportMd">导出 MD</button>
          </div>
        </header>

        <div class="cockpit-grid">
          <section class="doc-pane">
            <!-- 焦点追问 -->
            <div v-if="activeQuestion" class="focus-card">
              <div class="focus-head">
                <span class="eyebrow">建议下一句追问 · {{ activeQuestion.category }}</span>
                <button class="link-btn" @click="markAsked">标记已问 →</button>
              </div>
              <div class="focus-q">「{{ activeQuestion.question }}」</div>
              <div class="muted-sm" style="margin-top: 8px;">测：{{ activeQuestion.why }}</div>
            </div>

            <!-- 实时对话实录 -->
            <div class="doc-section">
              <div class="section-cap">实时对话实录（点击角色可纠错）</div>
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
              <div class="quick-input">
                <input
                  v-model="newNoteText"
                  placeholder="快速补充一条面试记录或逐字稿，回车写入…"
                  @keyup.enter="appendManualUtterance"
                />
                <button class="btn-mini" @click="appendManualUtterance">记录</button>
              </div>
            </div>
          </section>

          <!-- 右侧评分与雷达 -->
          <aside class="inspector">
            <div class="score-head">
              <span class="score-big num">{{ avgScore(currentCand) }}</span>
              <span class="verdict-pill">{{ currentCand.verdict }}</span>
            </div>

            <div class="metric-list num">
              <div class="metric-row" v-for="(item, label) in {
                '专业底子': currentCand.scores.tech_base,
                'AI 提效': currentCand.scores.ai_leverage,
                '可塑性': currentCand.scores.coachable,
                '抗压吃苦': currentCand.scores.grit,
                'FDE 潜质': currentCand.scores.fde_pm,
              }" :key="label">
                <div class="metric-top"><span>{{ label }}</span><b>{{ item.score.toFixed(1) }}</b></div>
                <div class="bar"><i :style="{ width: `${item.score * 10}%` }"></i></div>
              </div>
            </div>

            <div class="signal-wrap">
              <div class="section-cap">原声与简历雷达</div>
              <div v-for="(s, idx) in currentCand.signals" :key="idx" class="ins-card">
                <b :class="s.kind">{{ s.title }}</b>
                <span>{{ s.detail }}</span>
              </div>
            </div>
          </aside>
        </div>
      </template>

      <!-- 视图 2：横向对比总榜 -->
      <section v-else-if="activeTab === 'leaderboard'" class="page-pad">
        <h2 class="page-h2">候选人横向对比总榜</h2>
        <p class="muted-sm" style="margin-bottom: 18px;">按五维评分实时汇总，点击姓名直接进入面试驾驶舱。</p>
        <div class="table-box">
          <table class="num">
            <thead>
              <tr><th>候选人</th><th>初评</th><th>专业</th><th>AI</th><th>可塑</th><th>抗压</th><th>FDE</th><th>均分</th><th>定性</th></tr>
            </thead>
            <tbody>
              <tr v-for="c in candidates" :key="c.id" @click="selectedId = c.id; activeTab = 'cockpit'" style="cursor:pointer;">
                <td><b>{{ c.name }}</b></td>
                <td>{{ c.tier }}</td>
                <td>{{ c.scores.tech_base.score.toFixed(1) }}</td>
                <td>{{ c.scores.ai_leverage.score.toFixed(1) }}</td>
                <td>{{ c.scores.coachable.score.toFixed(1) }}</td>
                <td>{{ c.scores.grit.score.toFixed(1) }}</td>
                <td>{{ c.scores.fde_pm.score.toFixed(1) }}</td>
                <td><b>{{ avgScore(c) }}</b></td>
                <td><span class="verdict-pill">{{ c.verdict }}</span></td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <!-- 视图 3：岗位标准 Rubric -->
      <section v-else-if="activeTab === 'rubric' && rubric" class="page-pad">
        <div class="page-head-row">
          <div>
            <h2 class="page-h2">通用岗位标准（Rubric）</h2>
            <p class="muted-sm">自动注入简历解析、15s 实时追问与 90s 原声终评。</p>
          </div>
          <button class="btn-primary-sm" @click="handleSaveRubric">保存岗位标准</button>
        </div>
        <div class="form-card">
          <label class="field"><span>目标岗位</span><input v-model="rubric.role_title" /></label>
          <label class="field"><span>培养定位</span><textarea v-model="rubric.core_goal" rows="2"></textarea></label>
          <label class="field"><span>性格与偏好</span><textarea v-model="rubric.key_traits" rows="2"></textarea></label>
          <label class="field"><span>务实标准</span><textarea v-model="rubric.pragmatic_bar" rows="2"></textarea></label>
          <label class="field"><span>贯穿全场的通用母题（每行一条）</span><textarea v-model="rubricQuestionsText" rows="5"></textarea></label>
        </div>
      </section>

      <!-- 视图 4：模型配置与本地 CLI 检测 -->
      <section v-else-if="activeTab === 'settings' && config" class="page-pad">
        <div class="page-head-row">
          <div>
            <h2 class="page-h2">模型配置与本地 CLI 检测</h2>
            <p class="muted-sm">桌面端自动补全 Homebrew / nvm / ~/.local/bin 路径，一键检测可用 AI CLI 与音视频依赖。</p>
          </div>
          <div style="display:flex;gap:8px;">
            <button class="btn-mini" :disabled="detectingCli" @click="runCliDetect">
              {{ detectingCli ? "检测中…" : "重新检测本地 CLI" }}
            </button>
            <button class="btn-mini" @click="handleResetConfig">恢复默认</button>
            <button class="btn-primary-sm" @click="handleSaveConfig">保存配置</button>
          </div>
        </div>

        <!-- 本地 CLI 检测结果网格 -->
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

        <!-- 模型与引擎表单 -->
        <div class="form-card" style="margin-top: 18px;">
          <div class="grid-2">
            <label class="field">
              <span>主分析引擎</span>
              <select v-model="config.analyzer_backend">
                <option value="agy">Antigravity CLI (agy · 双通道推荐)</option>
                <option value="claude">Claude Code CLI</option>
                <option value="codex">OpenAI Codex CLI</option>
                <option value="gemini">Gemini CLI</option>
                <option value="ollama">Ollama 本地模型</option>
                <option value="openai_compatible">OpenAI 兼容接口（vLLM / DeepSeek 等）</option>
              </select>
            </label>
            <label class="field">
              <span>自定义 CLI 可执行路径（可选）</span>
              <input v-model="config.custom_cli_path" placeholder="留空自动从系统 PATH 解析" />
            </label>
            <label class="field">
              <span>Track A · 实时文字分析模型</span>
              <input v-model="config.text_model" />
            </label>
            <label class="field">
              <span>Track B · 原声切片精听模型</span>
              <input v-model="config.audio_model" />
            </label>
            <label class="field">
              <span>简历 PDF / 扫描件解析模型</span>
              <input v-model="config.parse_model" />
            </label>
            <label class="field">
              <span>阿里云百炼 DashScope API Key（实时 ASR）</span>
              <input v-model="config.dashscope_api_key" type="password" placeholder="sk-..." />
            </label>
            <label class="field">
              <span>OpenAI 兼容 Base URL（兜底）</span>
              <input v-model="config.openai_base_url" />
            </label>
            <label class="field">
              <span>OpenAI 兼容 API Key</span>
              <input v-model="config.openai_api_key" type="password" placeholder="sk-..." />
            </label>
            <label class="field">
              <span>CAM++ 声纹区分阈值（{{ config.vp_threshold.toFixed(2) }}）</span>
              <input v-model.number="config.vp_threshold" type="range" min="0.25" max="0.75" step="0.01" />
            </label>
            <label class="field">
              <span>文字增量分析 / 原声切片间隔（秒）</span>
              <div style="display:flex;gap:8px;">
                <input v-model.number="config.auto_analyze_interval_sec" type="number" min="8" max="120" />
                <input v-model.number="config.audio_chunk_sec" type="number" min="30" max="300" />
              </div>
            </label>
          </div>
        </div>
      </section>
    </div>
  </div>

  <div v-if="toast" class="toast">{{ toast }}</div>
</template>

<style scoped>
.desktop-shell { display: flex; height: 100vh; background: var(--bg); color: var(--text-1); }
.sidebar {
  width: 236px; background: var(--surface-2); border-right: 1px solid var(--border);
  display: flex; flex-direction: column; padding: 16px 12px; flex-shrink: 0;
}
.brand-row { display: flex; align-items: baseline; justify-content: space-between; padding: 2px 8px 14px; }
.brand-title { font-size: 14.5px; font-weight: 700; }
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
  height: 56px; padding: 0 26px; border-bottom: 1px solid var(--border);
  display: flex; align-items: center; justify-content: space-between;
}
.top-name { font-size: 15.5px; font-weight: 700; margin-right: 10px; }
.top-meta { font-size: 12.5px; color: var(--text-3); }
.top-right { display: flex; align-items: center; gap: 10px; }

.live-pill {
  display: inline-flex; align-items: center; gap: 6px; padding: 5px 12px; border-radius: 999px;
  background: var(--surface-2); color: var(--text-2); font-size: 12px; font-weight: 600; cursor: pointer;
}
.live-pill.active { background: var(--live-soft); color: var(--live); }
.live-dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; }

.cockpit-grid { flex: 1; display: grid; grid-template-columns: minmax(0, 1fr) 296px; min-height: 0; }
.doc-pane { padding: 24px 32px; overflow-y: auto; display: flex; flex-direction: column; gap: 22px; }
.focus-card {
  background: var(--bg); border: 1px solid var(--border); border-radius: 14px;
  padding: 18px 20px; box-shadow: var(--shadow-card);
}
.focus-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }
.eyebrow { font-size: 11.5px; font-weight: 600; color: var(--brand); }
.eyebrow.warn { color: var(--warn); }
.focus-q { font-size: 16.5px; font-weight: 600; line-height: 1.55; color: var(--text-1); }
.link-btn { border: none; background: transparent; color: var(--brand); font-size: 12px; font-weight: 600; cursor: pointer; }
.muted-sm { font-size: 12.5px; color: var(--text-2); }

.section-cap { font-size: 12px; font-weight: 600; color: var(--text-3); margin-bottom: 12px; }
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
  background: var(--bg); border-left: 1px solid var(--border); padding: 20px;
  overflow-y: auto; display: flex; flex-direction: column; gap: 20px;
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
.bar { height: 4px; border-radius: 99px; background: var(--border); overflow: hidden; }
.bar i { display: block; height: 100%; background: var(--text-1); border-radius: 99px; }
.ins-card {
  background: var(--surface); border: 1px solid var(--border); border-radius: 10px;
  padding: 10px 12px; font-size: 12.5px; color: var(--text-2); margin-bottom: 8px;
}
.ins-card b { display: block; color: var(--text-1); margin-bottom: 2px; font-size: 12px; }
.ins-card b.warn { color: var(--warn); }

.page-pad { padding: 26px 32px; overflow-y: auto; flex: 1; }
.page-head-row { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; margin-bottom: 18px; }
.page-h2 { font-size: 20px; font-weight: 700; margin-bottom: 4px; }
.table-box { background: var(--bg); border: 1px solid var(--border); border-radius: 12px; overflow: hidden; }
table { width: 100%; border-collapse: collapse; font-size: 13px; }
th, td { padding: 12px 14px; text-align: left; border-bottom: 1px solid var(--border); }
th { color: var(--text-3); font-size: 12px; }

.cli-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(280px, 1fr)); gap: 10px; }
.cli-card {
  background: var(--bg); border: 1px solid var(--border); border-radius: 12px; padding: 12px 14px;
}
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
.btn-mini:hover { border-color: var(--border-strong); }
.btn-primary-sm {
  padding: 6px 14px; border-radius: 8px; border: none; background: var(--brand);
  color: #ffffff; font-size: 12.5px; font-weight: 600; cursor: pointer;
}

/* 伴随浮窗 HUD 样式（显式声明 color: var(--text-1) 确保浅/深色清晰可读） */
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
.toast {
  position: fixed; bottom: 20px; right: 24px; background: var(--text-1); color: var(--surface);
  padding: 9px 16px; border-radius: 10px; font-size: 12.5px; font-weight: 500; box-shadow: var(--shadow-card);
}
.truncate { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
