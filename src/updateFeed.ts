import type { Translations } from "./i18n";
import type { ReleaseFeedInfo } from "./types";

/** Must match `GITHUB_RATE_LIMIT_ERROR_PREFIX` in src-tauri/src/updater.rs. */
export const GITHUB_RATE_LIMIT_ERROR_PREFIX = "RAJA_GITHUB_RATE_LIMIT:";

export interface GitHubRateLimitError {
  repo: string | null;
  /** Unix seconds when the GitHub API is expected to accept requests again. */
  resumeAt: number | null;
}

export function parseGitHubRateLimitError(raw: unknown): GitHubRateLimitError | null {
  const text = String(raw ?? "");
  const start = text.indexOf(GITHUB_RATE_LIMIT_ERROR_PREFIX);
  if (start < 0) return null;
  const rest = text.slice(start + GITHUB_RATE_LIMIT_ERROR_PREFIX.length);
  const end = rest.indexOf("}");
  if (!rest.startsWith("{") || end < 0) return { repo: null, resumeAt: null };
  try {
    const payload = JSON.parse(rest.slice(0, end + 1)) as {
      repo?: unknown;
      resumeAt?: unknown;
    };
    return {
      repo: typeof payload.repo === "string" ? payload.repo : null,
      resumeAt:
        typeof payload.resumeAt === "number" && Number.isFinite(payload.resumeAt)
          ? payload.resumeAt
          : null,
    };
  } catch {
    return { repo: null, resumeAt: null };
  }
}

function fill(template: string, vars: Record<string, string>): string {
  return template.replace(/\{(\w+)\}/g, (m, key: string) => vars[key] ?? m);
}

function resumeVars(resumeAt: number | null | undefined, nowMs = Date.now()) {
  if (resumeAt == null || !Number.isFinite(resumeAt)) {
    return { minutes: "60", time: "--:--" };
  }
  const minutes = Math.max(1, Math.ceil((resumeAt * 1000 - nowMs) / 60000));
  const d = new Date(resumeAt * 1000);
  const time = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  return { minutes: String(minutes), time };
}

/** Human-readable, localized updater error (rate limits get a reset ETA; others pass through). */
export function formatUpdaterError(err: unknown, t: Translations): string {
  const limit = parseGitHubRateLimitError(err);
  if (!limit) return String(err);
  return fill(t.updates.githubRateLimited, resumeVars(limit.resumeAt));
}

/** True when check metadata came from an expired cache during a GitHub API rate limit. */
export function isStaleCacheFeed(
  feed: ReleaseFeedInfo | null | undefined
): boolean {
  return feed?.source === "staleCache";
}

/** Localized notices for results served from a stale cache / manifest fallback. */
export function releaseFeedNotices(
  feed: ReleaseFeedInfo | null | undefined,
  t: Translations
): string[] {
  if (!feed) return [];
  const notices: string[] = [];
  if (feed.rateLimited) {
    const vars = resumeVars(feed.rateLimitResumeAt);
    notices.push(
      fill(
        feed.source === "manifestFallback"
          ? t.updates.feedFallbackNotice
          : t.updates.feedStaleNotice,
        vars
      )
    );
  }
  if (feed.prereleaseNotChecked) {
    notices.push(t.updates.prereleaseNotCheckedNotice);
  }
  return notices;
}
