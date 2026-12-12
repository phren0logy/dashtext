// Test-only driver inside the real action popup. No browser APIs are replaced.
const field = id => document.getElementById(id);
const ready = new MutationObserver(async () => {
  if (!field("status").textContent.startsWith("Review")) return;
  ready.disconnect();
  if (field("settings").open) {
    field("token").value = secret;
    field("connect").requestSubmit();
    while (field("save").disabled) await new Promise(resolve => setTimeout(resolve, 20));
    field("tags").value = "reading, web";
    field("flag").click();
    field("save").click();
  } else {
    field("source").value = "";
    field("content").dispatchEvent(new KeyboardEvent("keydown", {
      key: "Enter", ctrlKey: true, bubbles: true,
    }));
  }
});
ready.observe(field("status"), { childList: true });
