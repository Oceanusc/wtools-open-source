<!-- Ported from ZTools (MIT): internal-plugins/setting/src/components/common/Dropdown/Dropdown.vue -->
<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from "vue";

const props = defineProps({
  modelValue: { type: [String, Number, Boolean], required: true },
  options: { type: Array, required: true },
  placeholder: { type: String, default: "请选择" },
  disabled: { type: Boolean, default: false },
  id: { type: String, default: undefined },
  ariaLabel: { type: String, default: undefined },
});

const emit = defineEmits(["update:modelValue", "change"]);
const isOpen = ref(false);
const dropdownRef = ref(null);

const selectedLabel = computed(() => {
  const selected = props.options.find((opt) => opt.value === props.modelValue);
  return selected ? selected.label : props.placeholder;
});

function toggleDropdown() {
  if (props.disabled) return;
  isOpen.value = !isOpen.value;
}

function selectOption(option) {
  if (option.disabled) return;
  emit("update:modelValue", option.value);
  emit("change", option.value);
  isOpen.value = false;
}

function handleClickOutside(event) {
  if (dropdownRef.value && !dropdownRef.value.contains(event.target)) {
    isOpen.value = false;
  }
}

function handleKeydown(event) {
  if (event.key === "Escape" && isOpen.value) {
    event.stopPropagation();
    isOpen.value = false;
  }
}

onMounted(() => {
  document.addEventListener("click", handleClickOutside);
});

onBeforeUnmount(() => {
  document.removeEventListener("click", handleClickOutside);
});
</script>

<template>
  <div ref="dropdownRef" class="dropdown" :class="{ open: isOpen, disabled }" @keydown="handleKeydown">
    <button
      :id="id"
      type="button"
      class="dropdown-trigger"
      :aria-label="ariaLabel"
      :aria-expanded="isOpen"
      :disabled="disabled"
      @click="toggleDropdown"
    >
      <span class="dropdown-value">{{ selectedLabel }}</span>
      <svg class="dropdown-arrow" :class="{ rotate: isOpen }" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <path d="M4 6L8 10L12 6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>

    <Transition name="dropdown-menu">
      <div v-if="isOpen" class="dropdown-menu" role="listbox">
        <button
          v-for="option in options"
          :key="String(option.value)"
          type="button"
          role="option"
          class="dropdown-item"
          :class="{ active: option.value === modelValue, disabled: option.disabled }"
          :aria-selected="option.value === modelValue"
          :disabled="option.disabled"
          @click="selectOption(option)"
        >
          <span class="dropdown-item-label">{{ option.label }}</span>
          <svg v-if="option.value === modelValue" class="dropdown-item-check" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path d="M13 4L6 11L3 8" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
        </button>
      </div>
    </Transition>
  </div>
</template>

<style scoped>
.dropdown {
  position: relative;
  display: inline-block;
  min-width: 156px;
}

.dropdown-trigger {
  width: 100%;
  min-height: 32px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 5px 12px;
  background: var(--control-bg);
  border: 1.5px solid var(--control-border);
  border-radius: 6px;
  color: var(--text-color);
  font-size: 13px;
  font-weight: 500;
  cursor: pointer;
  transition: all 0.2s ease;
  outline: none;
  user-select: none;
}

.dropdown-trigger:not(:disabled):hover {
  background: var(--hover-bg);
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
}

.dropdown.open .dropdown-trigger {
  background: var(--active-bg);
  border-color: color-mix(in srgb, var(--primary-color), black 15%);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--primary-color) 16%, transparent);
}

.dropdown-trigger:disabled {
  opacity: 0.55;
  cursor: default;
}

.dropdown-value {
  flex: 1;
  text-align: left;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.dropdown-arrow {
  flex-shrink: 0;
  color: var(--text-secondary);
  transition: transform 0.2s ease;
}

.dropdown-arrow.rotate {
  transform: rotate(180deg);
}

.dropdown-menu {
  position: absolute;
  top: calc(100% + 4px);
  left: 0;
  right: 0;
  background: var(--card-bg, var(--bg-secondary));
  border: 1.5px solid var(--control-border);
  border-radius: 8px;
  box-shadow: 0 8px 24px rgba(0, 0, 0, 0.14);
  backdrop-filter: blur(24px);
  -webkit-backdrop-filter: blur(24px);
  overflow-x: hidden;
  overflow-y: auto;
  max-height: 260px;
  z-index: 1000;
  padding: 4px;
}

.dropdown-item {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 7px 10px;
  border-radius: 5px;
  color: var(--text-color);
  font-size: 13px;
  text-align: left;
  cursor: pointer;
  transition: background 0.15s ease, color 0.15s ease;
  user-select: none;
}

.dropdown-item:not(:disabled):hover {
  background: var(--hover-bg);
}

.dropdown-item.active {
  background: var(--active-bg);
  color: var(--primary-color);
  font-weight: 500;
}

.dropdown-item.disabled {
  opacity: 0.45;
  cursor: default;
}

.dropdown-item-label {
  flex: 1;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.dropdown-item-check {
  flex-shrink: 0;
  color: var(--primary-color);
}

.dropdown-menu-enter-active,
.dropdown-menu-leave-active {
  transition: opacity 0.15s ease, transform 0.15s ease;
}

.dropdown-menu-enter-from,
.dropdown-menu-leave-to {
  opacity: 0;
  transform: translateY(-4px);
}
</style>
