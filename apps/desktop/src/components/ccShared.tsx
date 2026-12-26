import { useEffect, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorCode } from "../commandCenter";

export type Loaded<T> = { data: T | null; error: string | null };
export type Source<T> = Loaded<T> & { isLoading: boolean };

export const NOTHING = { data: null, error: null };

export const nowSeconds = () => Math.floor(Date.now() / 1000);

export async function settle<T>(call: Promise<T>): Promise<Loaded<T>> {
  try {
    return { data: await call, error: null };
  } catch (thrown) {
    return { data: null, error: errorCode(thrown) };
  }
}

/** Asks the backend again whenever `version` changes. Demo mode never asks it. */
export function useSource<T>(command: string, demo: T, isDemo: boolean, version: number): Source<T> {
  const [state, setState] = useState<Loaded<T> & { isDemo: boolean; version: number }>({
    ...NOTHING,
    isDemo,
    version: -1,
  });

  useEffect(() => {
    let isCurrent = true;
    const load = isDemo ? Promise.resolve({ data: demo, error: null }) : settle(invoke<T>(command));
    void load.then((next) => {
      if (isCurrent) setState({ ...next, isDemo, version });
    });
    return () => {
      isCurrent = false;
    };
  }, [command, demo, isDemo, version]);

  // Real and demo data must never show side by side.
  const { data, error } = state.isDemo === isDemo ? state : NOTHING;
  return { data, error, isLoading: state.isDemo !== isDemo || state.version !== version };
}

export function Panel({
  id,
  title,
  children,
}: {
  id: string;
  title: string;
  children: ReactNode;
}) {
  return (
    <section className="card cc-panel" id={id} aria-labelledby={`${id}-title`}>
      <h3 id={`${id}-title`}>{title}</h3>
      {children}
    </section>
  );
}

/** A bar for a share of a known whole. The caller shows the value as text. */
export function Meter({ label, percent, tone }: { label: string; percent: number; tone?: string }) {
  const value = Math.min(100, Math.max(0, percent));
  return (
    <div
      className="cc-track"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(value)}
    >
      <span className={`cc-fill ${tone ?? ""}`} style={{ width: `${value}%` }} />
    </div>
  );
}
