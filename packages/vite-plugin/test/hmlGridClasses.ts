// The complete class inventory of HML's game-picker ("grid") screen, copied from
// src/renderer/src/{App.tsx, components/{GamePicker,GameCover,TitleBar,UpdatePill,Toast,ContextMenu}.tsx}
// and components/ui.tsx (Button ghost/quiet/primary, Icon, Spinner, MenuRows) at HML 634a969.
// TitleBar is its grid state: no game, so the brand, update pill and window buttons only.

const sources: string[] = [
  // App.tsx
  'flex h-full flex-col',
  'min-h-0 flex-1',
  'grid h-full place-items-center text-sm text-muted',
  // GamePicker.tsx
  'grid grid-cols-[repeat(auto-fill,minmax(148px,1fr))] gap-x-4 gap-y-6',
  'flex items-center gap-4 border-b border-line px-6 py-4',
  'shrink-0 text-base font-semibold tracking-tight',
  'relative flex-1',
  'sr-only',
  'pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted',
  'h-10 w-full max-w-xl rounded-lg border border-line bg-panel pr-3 pl-9 text-sm text-fg placeholder:text-muted focus:border-ember/70 focus:outline-none',
  'flex-1 overflow-y-auto px-6 py-5',
  'text-sm text-danger',
  'mb-4 text-sm text-muted',
  'mb-8 mt-8',
  'mb-4 flex items-center gap-3',
  'shrink-0 text-sm font-semibold text-muted',
  'h-px flex-1 bg-line',
  'group flex flex-col',
  'relative block aspect-[3/4] overflow-hidden rounded-lg bg-raised ring-1 ring-line group-hover:ring-2 group-hover:ring-ember/70',
  'absolute top-2 left-2 grid size-6 place-items-center rounded-full bg-ink/85 text-ember shadow backdrop-blur-sm',
  'size-3.5',
  'absolute top-2 right-2 rounded-full bg-ember px-2 py-0.5 text-[11px] font-semibold text-ink tabular-nums shadow',
  'absolute inset-x-2 bottom-2 flex flex-wrap gap-1',
  'rounded bg-ink/85 px-1.5 py-0.5 text-[11px] font-medium text-warn backdrop-blur-sm',
  'rounded bg-ink/85 px-1.5 py-0.5 text-[11px] font-medium text-teal backdrop-blur-sm',
  'mt-2 line-clamp-2 text-sm leading-snug font-medium',
  'text-xs text-muted tabular-nums',
  'mt-0.5 self-start text-xs text-muted underline-offset-2 opacity-0 group-hover:opacity-100 hover:text-ember hover:underline focus-visible:opacity-100',
  // GameCover.tsx
  'size-full object-cover',
  'grayscale-[0.7] opacity-70',
  'grid size-full place-items-center bg-[linear-gradient(160deg,#1f3a43,#132329)] text-3xl font-bold tracking-tight text-muted',
  // TitleBar.tsx (grid state)
  'relative z-[60] flex h-[38px] shrink-0 items-center border-b border-line bg-ink text-[13px] [-webkit-app-region:drag] pl-[78px] pl-3',
  'pointer-events-none flex shrink-0 items-center gap-2',
  'font-bold tracking-tight text-ember',
  'size-5 shrink-0',
  'flex shrink-0 items-center',
  'ml-2 [-webkit-app-region:no-drag]',
  'h-full min-w-4 flex-1',
  'flex h-full shrink-0',
  'grid h-full w-[46px] place-items-center text-muted transition-colors [-webkit-app-region:no-drag]',
  'hover:bg-raised hover:text-fg',
  'hover:bg-danger hover:text-white',
  'size-2.5',
  // UpdatePill.tsx
  'flex h-7 shrink-0 items-center gap-1.5 rounded-full px-3 text-xs font-medium',
  'border border-line text-muted',
  'size-3',
  'bg-ember text-ink hover:bg-ember-hover active:bg-ember-deep',
  // Toast.tsx
  'bg-danger bg-teal bg-ember',
  'pointer-events-none fixed right-4 bottom-4 z-50 flex w-[360px] max-w-[calc(100vw-2rem)] flex-col gap-2',
  'pointer-events-auto flex items-start gap-3 overflow-hidden rounded-lg border border-line bg-raised py-2.5 pr-2 pl-0 shadow-[0_16px_40px_-12px_rgba(0,0,0,0.7)] [animation:toast-in_180ms_ease-out]',
  'w-1 self-stretch',
  'flex-1 py-0.5 text-sm text-fg select-text',
  'h-6 shrink-0 rounded px-2 text-sm font-medium text-ember hover:bg-line/60',
  'grid size-6 shrink-0 place-items-center rounded text-muted hover:bg-line/60 hover:text-fg',
  // ContextMenu.tsx and ui.tsx MENU_PANEL
  'fixed z-[70]',
  'min-w-40 overflow-hidden whitespace-nowrap rounded-lg border border-line bg-raised py-1 shadow-[0_12px_32px_-8px_rgba(0,0,0,0.6)]',
  // ui.tsx Button (base, ghost, quiet, primary)
  'inline-flex h-9 shrink-0 items-center justify-center gap-2 rounded-md px-3 text-sm whitespace-nowrap transition-colors disabled:cursor-not-allowed',
  'bg-ember text-ink font-semibold hover:bg-ember-hover active:bg-ember-deep disabled:bg-raised disabled:text-muted',
  'border border-line text-fg hover:bg-raised hover:border-[#3a5664] disabled:text-muted',
  'text-muted hover:text-fg hover:bg-raised disabled:opacity-50',
  // ui.tsx Icon and Spinner
  'animate-spin',
  // ui.tsx MenuRows
  'my-1 h-px bg-line',
  'flex w-full items-center gap-2 py-1.5 pr-4 text-left text-sm hover:bg-line/60 disabled:cursor-not-allowed disabled:opacity-45 disabled:hover:bg-transparent pl-2 pl-3 text-danger text-fg',
  'grid size-4 shrink-0 place-items-center text-ember'
]

export const hmlGridClasses: string[] = [
  ...new Set(sources.flatMap((s) => s.split(/\s+/)).filter(Boolean))
]
