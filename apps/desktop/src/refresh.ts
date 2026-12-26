/** When the Command Center reads its sources again by itself. Times in seconds. */
import type { MemoryNow } from "./commandCenter";

/** Small local files and process lists. */
export const LIGHT_EVERY = 5 * 60;
/** Git in every project, folder sizes, usage logs and tool versions. */
export const HEAVY_EVERY = 30 * 60;

export type RefreshState = {
  lightAt: number;
  heavyAt: number;
  now: number;
  /** Nobody is looking, or an action is open. It catches up afterwards. */
  isPaused: boolean;
};

export function refreshDue({ lightAt, heavyAt, now, isPaused }: RefreshState) {
  // A clock that went back must not stop refreshing.
  const isDue = (at: number, every: number) => now - at >= every || now < at;
  return {
    light: !isPaused && isDue(lightAt, LIGHT_EVERY),
    heavy: !isPaused && isDue(heavyAt, HEAVY_EVERY),
  };
}

/**
 * Heavy reads wait only while memory is critical. Many Macs sit at "warning"
 * all day, and waiting then would mean never reading. Not knowing doesn't stop them.
 */
export function canReadHeavy(pressure: MemoryNow["pressure"] | null): boolean {
  return pressure !== "critical";
}
