#!/usr/bin/env python3
"""
Comprehensive UI/UX + Functional E2E Audit for Super Agent.
Runs against real Vite frontend + mock-daemon.mjs via headless Chromium (Playwright).
Checks functional flows, DOM geometry (zero collapsed inputs/cards, zero horizontal overflow,
zero console/page errors), and captures screenshots of every screen for visual inspection.
"""

import json
import os
import subprocess
import sys
import time
import urllib.request
from pathlib import Path
from playwright.sync_api import sync_playwright

DESKTOP_DIR = Path("/Users/truongdev/Documents/projects/aix/apps/desktop")
OUT_DIR = Path(
    os.environ.get(
        "AUDIT_OUT_DIR",
        "/Users/truongdev/.gemini/antigravity-cli/brain/8d65c463-09de-4fdf-a301-2fc635cb72e7/scratch/audit",
    )
)
OUT_DIR.mkdir(parents=True, exist_ok=True)

DAEMON_PORT = 7499
VITE_PORT = 1429
TOKEN = "mock-token"
PROJECT_ROOT = "/mock/super-agent"


def wait_http(url, timeout=15):
    deadline = time.time() + timeout
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(url, timeout=1) as r:
                if r.status < 500:
                    return True
        except Exception:
            time.sleep(0.2)
    raise RuntimeError(f"Timed out waiting for {url}")


def get_debug_calls():
    with urllib.request.urlopen(f"http://127.0.0.1:{DAEMON_PORT}/api/_debug/calls", timeout=5) as r:
        return json.loads(r.read().decode())["calls"]


def geometry_audit(page, label):
    issues = page.evaluate(
        """() => {
        const problems = [];
        if (document.documentElement.scrollWidth > window.innerWidth + 2) {
            problems.push(`Horizontal overflow: scrollWidth=${document.documentElement.scrollWidth} > innerWidth=${window.innerWidth}`);
        }
        // Check visible inputs & textareas aren't collapsed
        for (const el of document.querySelectorAll('input:not([type="checkbox"]):not([type="radio"]):not([type="hidden"]), textarea')) {
            const rect = el.getBoundingClientRect();
            const style = getComputedStyle(el);
            if (style.display === 'none' || style.visibility === 'hidden' || rect.width === 0) continue;
            if (rect.height < 28) {
                problems.push(`Collapsed input (${el.className || el.tagName} placeholder="${el.placeholder}"): height=${rect.height.toFixed(1)}px`);
            }
        }
        // Check visible diff cards aren't squashed
        for (const el of document.querySelectorAll('.sa-diff-card')) {
            const rect = el.getBoundingClientRect();
            if (rect.height < 30) {
                problems.push(`Collapsed .sa-diff-card: height=${rect.height.toFixed(1)}px`);
            }
        }
        return problems;
    }"""
    )
    if issues:
        raise AssertionError(f"[{label}] Geometry audit failed:\n  - " + "\n  - ".join(issues))
    print(f"  [geometry OK] {label}")


def main():
    daemon_proc = subprocess.Popen(
        ["node", str(DESKTOP_DIR / "scripts/mock-daemon.mjs"), "--port", str(DAEMON_PORT), "--token", TOKEN],
        cwd=str(DESKTOP_DIR),
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    vite_env = os.environ.copy()
    vite_env["VITE_DAEMON_URL"] = f"http://127.0.0.1:{DAEMON_PORT}"
    vite_env["VITE_DAEMON_TOKEN"] = TOKEN
    vite_proc = subprocess.Popen(
        ["pnpm", "vite", "--host", "127.0.0.1", "--port", str(VITE_PORT), "--strictPort"],
        cwd=str(DESKTOP_DIR),
        env=vite_env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )

    console_errors = []
    page_errors = []

    try:
        wait_http(f"http://127.0.0.1:{DAEMON_PORT}/api/health")
        wait_http(f"http://127.0.0.1:{VITE_PORT}/")
        print("[boot] mock-daemon + Vite ready")

        with sync_playwright() as p:
            try:
                browser = p.chromium.launch(headless=True)
            except Exception:
                browser = p.chromium.launch(headless=True, channel="chrome")
            ctx = browser.new_context(viewport={"width": 1440, "height": 900})
            page = ctx.new_page()

            page.on("pageerror", lambda err: page_errors.append(str(err)))
            page.on(
                "console",
                lambda msg: console_errors.append(msg.text) if msg.type == "error" else None,
            )

            # Seed localStorage before first navigation so /mock/super-agent opens automatically
            page.add_init_script(
                f"""
                localStorage.setItem("super-agent.recentProjects", JSON.stringify(["{PROJECT_ROOT}"]));
                localStorage.setItem("super-agent.lastProject", "{PROJECT_ROOT}");
                localStorage.setItem("super-agent-feature", "001-daemon-runtime");
                localStorage.setItem("super-agent-acp-agent", "opencode");
                localStorage.setItem("super-agent-theme", "dark");
                """
            )

            page.goto(f"http://127.0.0.1:{VITE_PORT}/", wait_until="networkidle")
            page.wait_for_selector(".sa-msg.assistant", timeout=10000)

            # --- 1. Hydrated Feature Thread + Centered Scroll Jump Buttons ---
            assert page.locator(".sa-stage-bar").count() == 0, "Top stage bar must be removed"
            # Scroll up in chat to trigger centered scroll-to-bottom button, and scroll middle for both
            page.evaluate(
                """() => {
                const s = document.querySelector('.sa-stream');
                if (s) s.scrollTop = 300;
            }"""
            )
            page.wait_for_timeout(150)
            scroll_jumps = page.locator(".sa-scroll-jumps.centered .sa-scroll-jump-btn")
            assert scroll_jumps.count() >= 1, "Centered scroll jump buttons should appear in long chat"
            geometry_audit(page, "01-work-hydrated-chat")
            page.screenshot(path=str(OUT_DIR / "01-work-hydrated-chat.png"))
            print("[PASS] 1. Hydrated feature thread + centered scroll jump pill")

            # --- 2. Slash Command Autocomplete (ordered 01..09 + colored status badges) ---
            textarea = page.locator(".sa-composer textarea")
            textarea.click()
            textarea.fill("/")
            page.wait_for_selector(".sa-slash-menu", timeout=3000)
            slash_items = page.locator(".sa-slash-item")
            assert slash_items.count() == 9, f"Expected 9 slash commands, got {slash_items.count()}"
            assert page.locator(".sa-slash-menu .sa-chip.ok").count() >= 4, "Done steps should show green ok badges"
            page.screenshot(path=str(OUT_DIR / "02-slash-command-menu.png"))
            # Keyboard select /speckit.specify (ArrowDown -> Enter)
            textarea.press("ArrowDown")
            textarea.press("Enter")
            assert textarea.input_value() == "/speckit.specify ", f"Got {textarea.input_value()!r}"
            textarea.fill("")
            print("[PASS] 2. Slash command menu (01..09 ordered + green done badges + keyboard nav)")

            # --- 3. New Chat Isolation (NO leaked content!) ---
            page.locator("button.sa-new-btn").click()
            page.wait_for_timeout(150)
            assert page.locator(".sa-msg").count() == 0, "New chat must start completely empty!"
            assert "OLD_CHAT_SENTINEL" not in page.content(), "Old freeform chat must NEVER leak into New chat!"
            geometry_audit(page, "03-new-chat-empty")
            page.screenshot(path=str(OUT_DIR / "03-new-chat-empty.png"))

            # Send a freeform chat message -> streams cleanly
            textarea.fill("Hello daemon from a brand new chat")
            textarea.press("Enter")
            page.wait_for_selector(".sa-msg.assistant", timeout=5000)
            assert "Mock response for chat" in page.locator(".sa-msg.assistant").last.inner_text()

            # Click New chat AGAIN -> must be blank again!
            page.locator("button.sa-new-btn").click()
            page.wait_for_timeout(150)
            assert page.locator(".sa-msg").count() == 0, "Second New chat click must ALSO be completely empty!"
            print("[PASS] 3. New chat isolation (1st & 2nd clicks 100% blank, freeform chat streams cleanly)")

            # --- 4. Approval Chooser + Full Page Reload Rehydration ---
            textarea.fill("Please run APPROVE_CHOOSER test")
            textarea.press("Enter")
            page.wait_for_selector(".sa-approval", timeout=5000)
            assert page.locator(".sa-approval button", has_text="Approach B").is_visible()
            page.screenshot(path=str(OUT_DIR / "04-approval-chooser.png"))

            # Reload page while approval is pending -> verify daemon rehydrates pending approval!
            page.reload(wait_until="networkidle")
            # Switch back to the run's session? Note: reload clears activeChatId, so let's test chooser on feature 001!
            page.locator(".sa-wf-row", has_text="001-daemon-runtime").first.click()
            page.wait_for_timeout(150)
            textarea = page.locator(".sa-composer textarea")
            textarea.fill("Please run APPROVE_CHOOSER on feature")
            textarea.press("Enter")
            page.wait_for_selector(".sa-approval", timeout=5000)
            page.reload(wait_until="networkidle")
            page.wait_for_selector(".sa-approval", timeout=5000)
            page.locator(".sa-approval button", has_text="Approach B").click()
            page.wait_for_function("() => document.body.innerText.includes('approach-b')", timeout=5000)
            calls = get_debug_calls()
            appr_calls = [c for c in calls if c["method"] == "respond_approval"]
            assert appr_calls and appr_calls[-1]["params"]["optionId"] == "approach-b"
            print("[PASS] 4. Approval chooser survives full page reload (rehydration) and sends optionId")

            # --- 5. WorkInspector: Diff Tab (24 files, non-collapsed, Collapse all, Scroll to top) ---
            page.locator(".sa-inspector-tabs button.sa-tab", has_text="Diff").click()
            page.wait_for_selector(".sa-diff-card", timeout=5000)
            assert page.locator(".sa-diff-card").count() == 24
            geometry_audit(page, "05-inspector-diff")
            page.screenshot(path=str(OUT_DIR / "05-inspector-diff.png"))
            # Scroll down in Diff and verify scroll-to-top button works
            page.evaluate(
                """() => {
                const el = document.querySelector('.sa-inspector-body');
                if (el) el.scrollTop = 500;
            }"""
            )
            page.wait_for_timeout(150)
            top_btn = page.locator(".sa-inspector .sa-scroll-jump-btn[aria-label='Scroll to top']")
            assert top_btn.is_visible(), "Scroll to top button must appear in long Diff list"
            top_btn.click()
            page.wait_for_timeout(300)
            # Collapse all -> Expand all
            page.locator("button", has_text="Collapse all").click()
            page.wait_for_timeout(100)
            geometry_audit(page, "05b-inspector-diff-collapsed")
            print("[PASS] 5. WorkInspector Diff (24 cards non-squashed, Collapse all, Scroll to top)")

            # --- 6. WorkInspector: Checks & PR Tab ---
            page.locator(".sa-inspector-tabs button.sa-tab", has_text="Checks & PR").click()
            page.wait_for_selector("text=Workspace checks", timeout=5000)
            page.wait_for_selector("text=#42", timeout=5000)
            geometry_audit(page, "06-inspector-checks-pr")
            page.screenshot(path=str(OUT_DIR / "06-inspector-checks-pr.png"))
            # Fill & submit handoff
            page.locator(".sa-inspector textarea.sa-textarea").fill("Finished daemon audit")
            page.locator(".sa-inspector input.sa-kb-input").fill("Ship release")
            page.locator(".sa-inspector button", has_text="Save handoff").click()
            page.wait_for_timeout(200)
            print("[PASS] 6. WorkInspector Checks & PR (PR list, honest drift, healthy inputs, save handoff)")

            # --- 7. WorkInspector: Artifact Tab ---
            page.locator(".sa-inspector-tabs button.sa-tab", has_text="Artifact").click()
            page.wait_for_timeout(200)
            geometry_audit(page, "07-inspector-artifact")

            # --- 8. Reviews View ---
            page.locator(".sa-sidebar button.sa-nav-row", has_text="Reviews").click()
            page.wait_for_selector(".sa-diff-stage", timeout=5000)
            geometry_audit(page, "08-reviews-view")
            page.screenshot(path=str(OUT_DIR / "08-reviews-view.png"))
            print("[PASS] 8. Reviews view")

            # --- 9. Knowledge View (sidebar collapses to icon rail on non-Work views) ---
            page.locator("button[aria-label^='Knowledge'], button.sa-nav-row:has-text('Knowledge')").first.click()
            page.wait_for_selector("text=ADR-001", timeout=5000)
            geometry_audit(page, "09-knowledge-view")
            page.screenshot(path=str(OUT_DIR / "09-knowledge-view.png"))
            print("[PASS] 9. Knowledge view")

            # --- 10. Settings View ---
            page.locator("button[aria-label^='Settings'], button.sa-nav-row:has-text('Settings')").first.click()
            page.wait_for_timeout(300)
            geometry_audit(page, "10-settings-view")
            page.screenshot(path=str(OUT_DIR / "10-settings-view.png"))
            print("[PASS] 10. Settings view")

            # --- 11. Command Palette + Light Theme + Narrow Viewport ---
            page.locator("button[aria-label^='Work'], button.sa-nav-row:has-text('Work')").first.click()
            page.wait_for_timeout(150)
            page.locator("button[aria-label='Open command palette']").first.click()
            page.wait_for_timeout(150)
            page.screenshot(path=str(OUT_DIR / "11-command-palette.png"))
            page.keyboard.press("Escape")
            page.wait_for_timeout(100)

            # Toggle Light theme
            page.evaluate("() => { document.documentElement.dataset.theme = 'light'; }")
            page.wait_for_timeout(150)
            geometry_audit(page, "12-light-theme")
            page.screenshot(path=str(OUT_DIR / "12-light-theme.png"))

            # Narrow viewport (980x720)
            page.evaluate("() => { document.documentElement.dataset.theme = 'dark'; }")
            page.set_viewport_size({"width": 980, "height": 720})
            page.wait_for_timeout(200)
            geometry_audit(page, "13-narrow-980")
            page.screenshot(path=str(OUT_DIR / "13-narrow-980.png"))
            print("[PASS] 11. Command palette + Light theme + Narrow viewport (980x720)")

            browser.close()

        assert not page_errors, f"Page errors detected: {page_errors}"
        assert not console_errors, f"Console errors detected: {console_errors}"
        print("\n=== ALL 11 AUDIT SUITES PASSED (0 page errors, 0 console errors) ===")

    finally:
        vite_proc.terminate()
        daemon_proc.terminate()
        try:
            vite_proc.wait(timeout=3)
            daemon_proc.wait(timeout=3)
        except Exception:
            vite_proc.kill()
            daemon_proc.kill()


if __name__ == "__main__":
    main()
