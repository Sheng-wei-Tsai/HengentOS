import { useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";
import { COPY } from "../commandCenter";
import type { Lang } from "../i18n";
import {
  countByFilter,
  FILTERS,
  lastTouched,
  MISSION_COPY,
  nextText,
  percentDone,
  splitCourses,
  splitVault,
  type CourseCard,
  type Filter,
  type MissionCopy,
  type MissionData,
  type Next,
  type Note,
  type OpenIn,
  type PendingApproval,
  type Place,
  type Progress,
  type ProjectCard,
} from "../missionControl";
import { DEMO_CONTEXT_HEALTH, type ContextHealthData } from "../contextHealth";
import { Meter, settle, useSource, type Source } from "./ccShared";
import { ContextHealth } from "./ContextHealth";

type Open = (place: Place, app: OpenIn) => void;
type Shared = { copy: MissionCopy; lang: Lang; onOpen: Open };

type Props = {
  mission: Source<MissionData>;
  lang: Lang;
  isDemo: boolean;
  onPreview: (id: string) => void;
  onOpenReviews: () => void;
  healthTick: number;
};

export function MissionControl({
  mission,
  lang,
  isDemo,
  onPreview,
  onOpenReviews,
  healthTick,
}: Props) {
  const copy = MISSION_COPY[lang];
  const { data, error } = mission;
  const health = useSource("get_context_health", DEMO_CONTEXT_HEALTH, isDemo, healthTick);

  const onOpen: Open = (place, app) => {
    if (isDemo) {
      toast(COPY[lang].drawer.demo);
      return;
    }
    void settle(invoke<null>("open_place", { place, app })).then((result) => {
      if (result.error) toast.error(COPY[lang].errors[result.error]);
    });
  };
  const shared = { copy, lang, onOpen };

  return (
    <section className="cc-mission" aria-labelledby="cc-mission-title">
      <h2 id="cc-mission-title">{copy.title}</h2>
      <ContextHealth health={health} lang={lang} />
      {error && <p className="card">{COPY[lang].errors[error]}</p>}
      {!data && !error && <p className="muted">{COPY[lang].loading}</p>}
      {data && (
        <>
          <Inbox data={data} onPreview={onPreview} {...shared} />
          <FocusCards data={data} onPreview={onPreview} {...shared} />
          <CourseTrack courses={data.courses} onOpenReviews={onOpenReviews} {...shared} />
          <Vault vault={data.vault} {...shared} />
        </>
      )}
    </section>
  );
}

function Inbox({
  data,
  onPreview,
  ...shared
}: Shared & { data: MissionData; onPreview: (id: string) => void }) {
  const { copy } = shared;
  const finished = data.approvals.filter((approval) => approval.finished);
  const unfinished = data.approvals.filter((approval) => !approval.finished);
  const rows = (approvals: PendingApproval[]) => (
    <ul className="cc-list">
      {approvals.map((approval) => (
        <li key={approval.action_id}>
          <div>
            <strong>{approval.title}</strong>
            <span className="cc-sub">
              {approval.repo} / {approval.child} · {copy.commits(approval.commits)}
              {approval.uncommitted > 0 && ` · ${copy.uncommitted(approval.uncommitted)}`}
            </span>
          </div>
          <button
            className="btn-ghost"
            aria-label={`${copy.review}: ${approval.title}`}
            onClick={() =>
              shared.onOpen({ kind: "child", repo: approval.repo, child: approval.child }, "orca")
            }
          >
            {copy.review}
          </button>
          <button
            className={approval.finished ? "btn-primary" : "btn-ghost"}
            aria-label={`${copy.approve}: ${approval.title}`}
            onClick={() => onPreview(approval.action_id)}
          >
            {copy.approve}
          </button>
        </li>
      ))}
    </ul>
  );
  return (
    <div className={`card cc-panel ${finished.length > 0 ? "cc-inbox" : ""}`} id="cc-inbox">
      <h3>
        {copy.inboxTitle}
        {finished.length > 0 && ` (${finished.length})`}
      </h3>
      {!data.orca_available && <p className="muted cc-notes">{copy.orcaOff}</p>}
      {finished.length === 0 ? <p className="muted">{copy.inboxEmpty}</p> : rows(finished)}
      {unfinished.length > 0 && (
        <details className="cc-details">
          <summary>{copy.inboxOpen(unfinished.length)}</summary>
          {rows(unfinished)}
        </details>
      )}
    </div>
  );
}

function FocusCards({
  data,
  onPreview,
  ...shared
}: Shared & { data: MissionData; onPreview: (id: string) => void }) {
  const { copy, lang } = shared;
  const courses = splitCourses(data.courses).focus;
  const approve = (project: ProjectCard) => {
    const waiting = data.approvals.filter((a) => a.finished && a.repo === project.name);
    if (waiting.length === 1) onPreview(waiting[0].action_id);
    else document.getElementById("cc-inbox")?.scrollIntoView({ block: "start" });
  };
  return (
    <div>
      <h3>{copy.focusTitle}</h3>
      {data.focus.length + courses.length === 0 && <p className="muted">{copy.focusEmpty}</p>}
      <div className="cc-focus">
        {data.focus.map((project) => (
          <FocusCard
            key={project.name}
            kind={copy.project}
            name={project.name}
            sub={project.phase}
            place={{ kind: "project", name: project.name }}
            leftOffLabel={copy.leftOff}
            leftOff={project.left_off}
            progress={project.progress}
            next={project.next}
            touched={lastTouched(project.days_since, lang)}
            {...shared}
          >
            {project.approvals > 0 && (
              <button className="btn-ghost" onClick={() => approve(project)}>
                {copy.approvals(project.approvals)}
              </button>
            )}
          </FocusCard>
        ))}
        {courses.map((course) => (
          <FocusCard
            key={course.id}
            kind={copy.course}
            name={course.name}
            sub={course.provider}
            place={{ kind: "course", id: course.id }}
            leftOffLabel={copy.current}
            leftOff={course.current}
            progress={course.progress}
            next={course.next}
            touched={lastTouched(course.days_since, lang)}
            {...shared}
          />
        ))}
      </div>
    </div>
  );
}

function FocusCard({
  kind,
  name,
  sub,
  place,
  leftOffLabel,
  leftOff,
  progress,
  next,
  touched,
  children,
  copy,
  lang,
  onOpen,
}: Shared & {
  kind: string;
  name: string;
  sub: string | null;
  place: Place;
  leftOffLabel: string;
  leftOff: Note | null;
  progress: Progress | null;
  next: Next;
  touched: string;
  children?: ReactNode;
}) {
  return (
    <article className="card cc-focus-card">
      <header>
        <div>
          <h4>{name}</h4>
          <span className="cc-sub">{[kind, sub].filter(Boolean).join(" · ")}</span>
        </div>
        <span className="cc-sub">{touched}</span>
      </header>
      <dl>
        <div>
          <dt>{leftOffLabel}</dt>
          <dd>
            {leftOff ? leftOff.text : copy.nothingYet}
            {leftOff && <SourceTag source={leftOff.source} copy={copy} />}
          </dd>
        </div>
        <div>
          <dt>{copy.progress}</dt>
          <dd>
            <ProgressBar progress={progress} label={name} copy={copy} />
          </dd>
        </div>
        <div className="cc-next">
          <dt>{copy.next}</dt>
          <dd>
            {nextText(next, lang)}
            {next.kind === "text" && <SourceTag source={next.source} copy={copy} />}
          </dd>
        </div>
      </dl>
      <footer>
        <button
          className="btn-primary"
          aria-label={`${copy.openOrca}: ${name}`}
          onClick={() => onOpen(place, "orca")}
        >
          {copy.openOrca}
        </button>
        {children}
        <button
          className="btn-ghost"
          aria-label={`${copy.openTerminal}: ${name}`}
          onClick={() => onOpen(place, "terminal")}
        >
          {copy.openTerminal}
        </button>
      </footer>
    </article>
  );
}

function SourceTag({ source, copy }: { source: Note["source"]; copy: MissionCopy }) {
  return <span className="cc-sub">{copy.sources[source]}</span>;
}

function ProgressBar({
  progress,
  label,
  copy,
}: {
  progress: Progress | null;
  label: string;
  copy: MissionCopy;
}) {
  if (!progress) return <span className="muted">{copy.noProgress}</span>;
  const percent = percentDone(progress);
  return (
    <>
      <Meter label={`${copy.progress}: ${label}`} percent={percent} />
      <span className="cc-sub">
        {percent}% · {copy.steps(progress.done, progress.total)} · {copy.sources[progress.source]}
      </span>
    </>
  );
}

function CourseTrack({
  courses,
  onOpenReviews,
  ...shared
}: Shared & { courses: CourseCard[]; onOpenReviews: () => void }) {
  const { copy } = shared;
  const { track, paused } = splitCourses(courses);
  const rows = (list: CourseCard[]) => (
    <ul className="cc-list">
      {list.map((course) => (
        <CourseRow key={course.id} course={course} onOpenReviews={onOpenReviews} {...shared} />
      ))}
    </ul>
  );
  return (
    <div className="card cc-panel">
      <h3>{copy.coursesTitle}</h3>
      {track.length === 0 && (
        <p className="muted">{courses.length === 0 ? copy.coursesEmpty : copy.noActive}</p>
      )}
      {rows(track)}
      {paused.length > 0 && (
        <details className="cc-details">
          <summary>{copy.paused(paused.length)}</summary>
          {rows(paused)}
        </details>
      )}
    </div>
  );
}

function CourseRow({
  course,
  onOpenReviews,
  copy,
  lang,
  onOpen,
}: Shared & { course: CourseCard; onOpenReviews: () => void }) {
  return (
    <li>
      <div>
        <strong>{course.name}</strong>{" "}
        {course.needs_nudge && <span className="cc-tag attention">! {copy.nudge}</span>}
        <span className="cc-sub">
          {[course.current?.text, lastTouched(course.days_since, lang)].filter(Boolean).join(" · ")}
        </span>
        <span className="cc-sub">
          {copy.next}: {nextText(course.next, lang)}
        </span>
        {course.progress && (
          <ProgressBar progress={course.progress} label={course.name} copy={copy} />
        )}
      </div>
      {course.reviews_due > 0 && (
        <button className="btn-ghost" onClick={onOpenReviews}>
          {copy.reviewsDue(course.reviews_due)}
        </button>
      )}
      <button
        className="btn-ghost"
        aria-label={`${copy.openTerminal}: ${course.name}`}
        onClick={() => onOpen({ kind: "course", id: course.id }, "terminal")}
      >
        {copy.openTerminal}
      </button>
    </li>
  );
}

function Vault({ vault, ...shared }: Shared & { vault: ProjectCard[] }) {
  const { copy } = shared;
  const [filter, setFilter] = useState<Filter>("all");
  const counts = countByFilter(vault);
  const { open, collapsed } = splitVault(vault, filter);
  const rows = (projects: ProjectCard[]) => (
    <ul className="cc-list">
      {projects.map((project) => (
        <ProjectRow key={project.name} project={project} {...shared} />
      ))}
    </ul>
  );
  return (
    <div className="card cc-panel">
      <h3>{copy.vaultTitle}</h3>
      <div className="cc-filters" role="group" aria-label={copy.vaultTitle}>
        {FILTERS.map((option) => (
          <button
            key={option}
            className="cc-pill"
            aria-pressed={option === filter}
            onClick={() => setFilter(option)}
          >
            {copy.filters[option]} {counts[option]}
          </button>
        ))}
      </div>
      {open.length + collapsed.length === 0 && <p className="muted">{copy.vaultEmpty}</p>}
      {rows(open)}
      {collapsed.length > 0 && (
        <details className="cc-details">
          <summary>{copy.vaultMore(collapsed.length)}</summary>
          {rows(collapsed)}
        </details>
      )}
    </div>
  );
}

function ProjectRow({ project, copy, lang, onOpen }: Shared & { project: ProjectCard }) {
  const facts = [
    lastTouched(project.days_since, lang),
    project.approvals > 0 && copy.approvals(project.approvals),
    project.uncommitted > 0 && copy.uncommitted(project.uncommitted),
  ];
  return (
    <li>
      <div>
        <strong>{project.name}</strong>
        <span className="cc-sub">
          {[project.left_off?.text, ...facts].filter(Boolean).join(" · ")}
        </span>
        <span className="cc-sub">
          {copy.next}: {nextText(project.next, lang)}
        </span>
      </div>
      <button
        className="btn-ghost"
        aria-label={`${copy.openOrca}: ${project.name}`}
        onClick={() => onOpen({ kind: "project", name: project.name }, "orca")}
      >
        {COPY[lang].open}
      </button>
    </li>
  );
}
