<!-- Ported from ZTools (MIT), a4d0459: views/SyncSetting/SyncSetting.vue. -->

<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { syncHost } from "../../host/sync";

const props = defineProps({ ready: Boolean });
const identity = ref(null);
const server = ref("");
const username = ref("");
const password = ref("");
const busy = ref(false);
const manualConflict = ref(null);
const attachmentConflict = ref(null);
const automatic = ref(null);
const message = ref("");
const error = ref(false);
const conflict = computed(() => automatic.value?.enabled ? automatic.value.conflict : manualConflict.value);
let autoRequest = 0;
let stopped = false;
let stopListening;

async function action(work) {
  if (busy.value) return;
  busy.value = true;
  message.value = "";
  error.value = false;
  try { await work(); }
  catch (problem) { message.value = String(problem); error.value = true; }
  finally { busy.value = false; }
}

function loginPrivate() {
  const args = { server: server.value, username: username.value.trim(), password: password.value };
  password.value = "";
  return action(async () => {
    identity.value = await syncHost.privateLogin(args);
    message.value = "已登录同步服务器";
  });
}

function logoutPrivate() {
  return action(async () => {
    await syncHost.privateLogout();
    identity.value = null;
    manualConflict.value = null;
    attachmentConflict.value = null;
  });
}

function syncNow(useRemote) {
  const resolution = typeof useRemote === "boolean" && conflict.value
    ? { revision: conflict.value, useRemote } : null;
  return action(async () => {
    const result = await syncHost.syncSettings(resolution);
    manualConflict.value = result.status === "conflict" ? result.revision : null;
    await loadAutomatic();
    if (resolution && result.status === "conflict") message.value = "同步版本已变化，请重新确认要保留的设置。";
    if (result.status === "uploaded") message.value = "已上传本机设置";
    if (result.status === "downloaded") message.value = "已应用云端设置";
    if (result.status === "upToDate") message.value = "本机和云端设置一致";
  });
}

function syncAttachments(useRemote) {
  const resolution = typeof useRemote === "boolean" && attachmentConflict.value
    ? { revision: attachmentConflict.value.revision, useRemote } : null;
  return action(async () => {
    const result = await syncHost.syncAttachments(resolution);
    attachmentConflict.value = result.status === "conflict" ? result : null;
    if (!attachmentConflict.value) {
      message.value = `已同步插件附件。共 ${result.records} 条，上传 ${result.uploaded} 个，下载 ${result.downloaded} 个。`;
    }
  });
}

async function loadAutomatic() {
  const request = ++autoRequest;
  try {
    const status = await syncHost.automatic(null);
    if (!stopped && request === autoRequest) automatic.value = status;
  } catch (problem) {
    if (!stopped && request === autoRequest) {
      message.value = String(problem);
      error.value = true;
    }
  }
}

async function setAutomatic(enabled, event) {
  await action(async () => {
    await syncHost.automatic(enabled);
    await loadAutomatic();
  });
  if (event) event.target.checked = Boolean(automatic.value?.enabled);
}

watch(identity, loadAutomatic, { immediate: true });
watch(identity, () => { attachmentConflict.value = null; });

onMounted(() => {
  window.addEventListener("focus", loadAutomatic);
  syncHost.privateStatus().then((status) => { identity.value = status; }).catch((problem) => {
    message.value = String(problem);
    error.value = true;
  });
  syncHost.onAutomaticChanged(loadAutomatic).then((dispose) => {
    if (stopped) dispose();
    else {
      stopListening = dispose;
      loadAutomatic();
    }
  }).catch((problem) => {
    message.value = String(problem);
    error.value = true;
  });
});

onBeforeUnmount(() => {
  stopped = true;
  window.removeEventListener("focus", loadAutomatic);
  stopListening?.();
});
</script>

<template>
  <div class="content-panel">
    <div class="main-content">
      <div class="sync-toolbar">
        <h2>私有同步服务器</h2>
        <button v-if="identity" class="control-btn primary" type="button" :disabled="busy || automatic?.running || !ready" @click="syncNow()">
          {{ busy ? "同步中…" : "立即同步" }}
        </button>
      </div>
      <div class="service-settings">
        <div v-if="identity" class="private-session-summary">
          <div class="private-session-details"><span>{{ identity.server }}</span><span>{{ identity.username }}</span></div>
          <button class="control-btn" type="button" :disabled="busy || automatic?.running" @click="logoutPrivate">注销登录</button>
        </div>
        <form v-else class="private-login-form" @submit.prevent="loginPrivate">
          <label>服务器地址<input v-model="server" type="url" placeholder="https://sync.example.com" autocomplete="url" required /></label>
          <label>用户名<input v-model="username" autocomplete="username" maxlength="240" required /></label>
          <label>密码<input v-model="password" type="password" maxlength="2048" autocomplete="current-password" required /></label>
          <button type="submit" class="control-btn primary" :disabled="busy">{{ busy ? "登录中…" : "登录同步服务器" }}</button>
        </form>
      </div>
      <p class="sync-tips">同步主题、搜索布局、紧凑顶部栏和搜索框固定项。</p>
      <div v-if="identity" class="sync-actions">
        <button class="control-btn" type="button" :disabled="busy || automatic?.running" @click="syncAttachments()">
          同步插件附件
        </button>
        <span class="sync-tips">手动同步插件保存的附件</span>
      </div>
      <div v-if="attachmentConflict && identity" class="sync-conflict" role="status">
        <p>有 {{ attachmentConflict.count }} 条附件在本机和云端的版本不同。</p>
        <div class="sync-actions">
          <button class="control-btn" type="button" :disabled="busy || automatic?.running" @click="syncAttachments(true)">保留云端冲突项</button>
          <button class="control-btn" type="button" :disabled="busy || automatic?.running" @click="syncAttachments(false)">保留本机冲突项</button>
        </div>
      </div>
      <label v-if="identity" class="header-toggle">
        <input type="checkbox" :checked="Boolean(automatic?.enabled)" :disabled="busy || !automatic || !ready"
          @change="setAutomatic($event.target.checked, $event)" /> 在后台自动同步设置
      </label>
      <p v-if="automatic?.enabled" class="sync-tips" role="status">
        <span v-if="automatic.running">正在后台同步…</span>
        <span v-else-if="automatic.conflict">自动同步已暂停，等待选择保留的版本。</span>
        <span v-else-if="automatic.lastSuccessAt">上次成功同步 {{ new Date(automatic.lastSuccessAt).toLocaleString('zh-CN', { hour12: false }) }}</span>
        <span v-else>后台每分钟检查一次。</span>
      </p>
      <div v-else-if="automatic?.awaitingAccount" class="sync-actions">
        <span class="sync-tips">自动同步已暂停，等待原账号重新登录。</span>
        <button class="control-btn" type="button" :disabled="busy" @click="setAutomatic(false)">关闭自动同步</button>
      </div>
      <div v-if="conflict" class="sync-conflict" role="status">
        <p>本机和云端的设置不同，请选择要保留的版本。</p>
        <div class="sync-actions">
          <button class="control-btn" type="button" :disabled="busy || automatic?.running || !ready" @click="syncNow(true)">使用云端设置</button>
          <button class="control-btn" type="button" :disabled="busy || automatic?.running || !ready" @click="syncNow(false)">将本机设置上传到云端</button>
        </div>
      </div>
      <p v-if="automatic?.error && automatic.error !== message" class="sync-result error" role="status">{{ automatic.error }}</p>
      <p v-if="message" class="sync-result" :class="{ error }" role="status">{{ message }}</p>
    </div>
  </div>
</template>

<style scoped>
.content-panel {
  position: relative;
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: var(--bg-color);
}

.main-content {
  position: absolute;
  inset: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 20px;
}

.sync-toolbar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 20px;
  margin-bottom: 20px;
  flex-shrink: 0;
}

.header-toggle {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.sync-toolbar h2 { margin: 0; font-size: 16px; }

.service-settings {
  padding: 0 0 20px;
  border-bottom: 1px solid var(--divider-color);
}

.private-login-form { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; align-items: end; }
.private-login-form label, .private-session-details { display: grid; gap: 6px; min-width: 0; font-size: 13px; color: var(--text-secondary); }
.private-login-form input {
  min-width: 0;
  border: 1.5px solid var(--control-border);
  background: var(--control-bg);
  border-radius: 6px;
  padding: 7px 10px;
  transition: all 0.2s ease;
}
.private-login-form input:focus {
  outline: none;
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  background: var(--active-bg);
}
.private-session-summary { display: flex; justify-content: space-between; align-items: center; gap: 16px; overflow-wrap: anywhere; }
.sync-tips, .sync-conflict, .sync-result { font-size: 13px; color: var(--text-secondary); margin-top: 14px; }
.sync-actions { margin-top: 8px; display: flex; gap: 8px; flex-wrap: wrap; }
.sync-result.error { color: var(--danger-color); }
</style>
