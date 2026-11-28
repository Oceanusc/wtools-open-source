const cards = document.getElementById("cards");
for (const memo of window.memoReminderCards ?? []) {
  const item = document.createElement("article");
  const title = document.createElement("h2");
  title.textContent = memo.title;
  item.append(title);
  if (memo.body) {
    const preview = document.createElement("p");
    preview.textContent = memo.body;
    item.append(preview);
  }
  cards.append(item);
}

const close = () => window.__TAURI__.window.getCurrentWindow().close();
const dismiss = document.getElementById("dismiss");
dismiss.addEventListener("click", close);
setTimeout(close, 30_000);
