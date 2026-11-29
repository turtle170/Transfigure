// Transfigure site: copy buttons, download tabs, latest version, feedback form.

document.addEventListener("DOMContentLoaded", () => {
  // Copy buttons on every code block.
  for (const block of document.querySelectorAll(".code")) {
    const pre = block.querySelector("pre");
    const button = document.createElement("button");
    button.className = "copy";
    button.type = "button";
    button.textContent = "Copy";
    button.addEventListener("click", async () => {
      // Copy only the commands: drop prompts and trailing comments.
      const text = [...pre.childNodes]
        .filter((n) => !(n.classList && (n.classList.contains("prompt") || n.classList.contains("c"))))
        .map((n) => n.textContent)
        .join("")
        .split("\n")
        .map((l) => l.trimEnd())
        .join("\n")
        .trim();
      try {
        await navigator.clipboard.writeText(text);
        button.textContent = "Copied";
        button.classList.add("done");
      } catch {
        button.textContent = "Press Ctrl+C";
        const range = document.createRange();
        range.selectNodeContents(pre);
        getSelection().removeAllRanges();
        getSelection().addRange(range);
      }
      setTimeout(() => {
        button.textContent = "Copy";
        button.classList.remove("done");
      }, 1800);
    });
    block.append(button);
  }

  // Install command bar: pick a package manager, copy the command.
  for (const bar of document.querySelectorAll("[data-cmdbar]")) {
    const text = bar.querySelector("[data-cmd-text]");
    const copy = bar.querySelector("[data-copy-cmd]");
    const choices = [...bar.querySelectorAll("[data-cmd]")];
    const pick = (b) => {
      for (const c of choices) c.setAttribute("aria-selected", String(c === b));
      text.textContent = b.dataset.cmd;
    };
    choices.forEach((b) => b.addEventListener("click", () => pick(b)));
    if (/Windows/.test(navigator.userAgent)) pick(choices.find((b) => b.textContent === "scoop") || choices[0]);
    copy.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(text.textContent);
        copy.textContent = "Copied";
        copy.classList.add("done");
      } catch {
        getSelection().selectAllChildren(text);
        copy.textContent = "Press Ctrl+C";
      }
      setTimeout(() => {
        copy.textContent = "Copy";
        copy.classList.remove("done");
      }, 1800);
    });
  }

  // Download tabs, opening on the visitor's system.
  const tabs = [...document.querySelectorAll('.tabs [role="tab"]')];
  if (tabs.length) {
    const select = (tab, focus) => {
      for (const t of tabs) {
        const on = t === tab;
        t.setAttribute("aria-selected", String(on));
        t.tabIndex = on ? 0 : -1;
        document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
      }
      if (focus) tab.focus();
    };
    tabs.forEach((t, i) => {
      t.addEventListener("click", () => select(t, false));
      t.addEventListener("keydown", (e) => {
        const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
        if (step) select(tabs[(i + step + tabs.length) % tabs.length], true);
      });
    });
    const ua = navigator.userAgent;
    const id = /Windows/.test(ua) ? "tab-windows" : /Linux|X11/.test(ua) && !/Android/.test(ua) ? "tab-linux" : "tab-mac";
    select(document.getElementById(id), false);
  }

  // "Download for Mac" becomes "Download for Windows" on Windows, and so on.
  const ua = navigator.userAgent;
  const system = /Windows/.test(ua) ? "windows" : /Linux|X11/.test(ua) && !/Android/.test(ua) ? "linux" : "mac";
  for (const a of document.querySelectorAll("[data-app-download]")) {
    const label = a.querySelector("[data-app-label]");
    if (system === "windows") { a.href = "/install-windows"; label.textContent = "Download for Windows"; }
    if (system === "linux") { a.href = "/download"; label.textContent = "Download for Linux"; }
  }

  // Install guides start their download on arrival (once: not again on reload).
  const auto = document.querySelector("[data-autodownload]");
  if (auto) {
    const key = "tfg-dl:" + auto.dataset.autodownload;
    if (!sessionStorage.getItem(key) && !new URLSearchParams(location.search).has("nodl")) {
      sessionStorage.setItem(key, "1");
      setTimeout(() => { location.href = auto.dataset.autodownload; }, 400);
    }
  }

  // Latest release version.
  const slots = document.querySelectorAll("[data-latest-version]");
  if (slots.length) {
    fetch("/api/latest")
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => {
        if (d && d.version) for (const s of slots) s.textContent = d.version;
      })
      .catch(() => {});
  }

  // Feedback form.
  const form = document.getElementById("feedback");
  if (form) {
    const status = document.getElementById("feedback-status");
    const show = (kind, text) => {
      status.hidden = false;
      status.className = `status ${kind}`;
      status.textContent = text;
    };
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const data = Object.fromEntries(new FormData(form));
      if ((data.message || "").trim().length < 5) {
        show("err", "Please write a few words first.");
        form.message.focus();
        return;
      }
      const button = form.querySelector('button[type="submit"]');
      button.disabled = true;
      button.textContent = "Sending…";
      try {
        const r = await fetch("/api/feedback", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify(data),
        });
        const body = await r.json().catch(() => ({}));
        if (r.ok) {
          form.reset();
          show("ok", "Thanks! Your feedback was sent.");
        } else {
          show("err", body.error || "Something went wrong. Please try again in a minute.");
        }
      } catch {
        show("err", "Couldn't reach the server. Check your connection and try again.");
      } finally {
        button.disabled = false;
        button.textContent = "Send feedback";
      }
    });
  }
});
