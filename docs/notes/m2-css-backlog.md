# M2 CSS backlog


Unsupported CSS found by the strict build of HML's KarUI renderer (`KARUI_CSS_STRICT=1`, HML 634a969) at Task 4, outside the D1 allow-list. Tasks 5-8 burn it down; Task 8 turns `strict` on in `apps/hml/vite.config.ts`.


98 items. Columns: candidate or rule, declaration, file:line, category.


| Candidate / rule | Declaration | Location | Category |
|---|---|---|---|
| `[&::-webkit-details-marker]:hidden` | `(unsupported variant [&::-webkit-details-marker]:)` | src/components/ui.tsx:327 | variant |
| `[&[open]]:opacity-100` | `(unsupported variant [&[open]]:)` | src/components/ProfileSidebar.tsx:209 | variant |
| `[:root[data-game-colors]_&]:shadow-[0_8px_22px_-8px_var(--color-ember)]` | `(unsupported variant [:root[data-game-colors]_&]:)` | src/components/ProfileSidebar.tsx:110 | variant |
| `[[open]>&]:bg-raised` | `(unsupported variant [[open]>&]:)` | src/components/TitleBar.tsx:73 | variant |
| `[[open]>&]:text-fg` | `(unsupported variant [[open]>&]:)` | src/components/TitleBar.tsx:73 | variant |
| `after:bg-ember` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `after:opacity-0` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `after:rounded-full` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `after:size-2` | `(unsupported variant after:)` | src/components/GithubDialog.tsx:19 | variant |
| `group-focus-visible:invisible` | `(unsupported variant group-focus-visible:)` | src/components/LaunchBar.tsx:338 | variant |
| `group-focus-visible:visible` | `(unsupported variant group-focus-visible:)` | src/components/LaunchBar.tsx:341 | variant |
| `group-focus-within:opacity-100` | `(unsupported variant group-focus-within:)` | src/components/ProfileSidebar.tsx:209 | variant |
| `has-[:checked]:bg-ember/[0.07]` | `(unsupported variant has-[:checked]:)` | src/components/GithubDialog.tsx:17 | variant |
| `has-[:checked]:border-ember/60` | `(unsupported variant has-[:checked]:)` | src/components/GithubDialog.tsx:17 | variant |
| `has-[:disabled]:cursor-default` | `(unsupported variant has-[:disabled]:)` | src/components/GithubDialog.tsx:202 | variant |
| `has-[:disabled]:opacity-60` | `(unsupported variant has-[:disabled]:)` | src/components/GithubDialog.tsx:202 | variant |
| `has-[:focus-visible]:outline-2` | `(unsupported variant has-[:focus-visible]:)` | src/components/GithubDialog.tsx:17 | variant |
| `has-[:focus-visible]:outline-ember` | `(unsupported variant has-[:focus-visible]:)` | src/components/GithubDialog.tsx:17 | variant |
| `last:border-b-0` | `(unsupported variant last:)` | src/components/GhVersionDialog.tsx:86 | variant |
| `max-[1000px]:sr-only` | `(unsupported variant max-[1000px]:)` | src/components/ModList.tsx:347 | variant |
| `not-last:border-b` | `(unsupported variant not-last:)` | src/components/ImportDialog.tsx:290 | variant |
| `peer-checked:after:opacity-100` | `(unsupported variant peer-checked:after:)` | src/components/GithubDialog.tsx:19 | variant |
| `peer-checked:border-ember` | `(unsupported variant peer-checked:)` | src/components/GithubDialog.tsx:19 | variant |
| `[animation:dialog-in_160ms_ease-out]` | `animation: dialog-in 160ms ease-out` | src/components/ui.tsx:113 | animation |
| `[animation:toast-in_180ms_ease-out]` | `animation: toast-in 180ms ease-out` | src/components/Toast.tsx:23 | animation |
| `[grid-area:1/1]` | `grid-area: 1/1` | src/components/LaunchBar.tsx:338 | layout |
| `[overflow-wrap:anywhere]` | `overflow-wrap: anywhere` | src/components/SettingsDialog.tsx:481 | text |
| `accent-ember` | `accent-color: var(--color-ember)` | src/components/GhVersionDialog.tsx:99 | paint |
| `animate-pulse` | `animation: var(--animate-pulse)` | src/components/ImportDialog.tsx:398 | animation |
| `animate-spin` | `animation: var(--animate-spin)` | src/components/Browse.tsx:251 | animation |
| `bg-[linear-gradient(90deg,var(--color-ink)_0%,color-mix(in_srgb,var(--color-ink)_65%,transparent)_45%,transparent_90%),linear-gradient(0deg,var(--color-ink)_0%,transparent_75%)]` | `background-image: linear-gradient(90deg,var(--color-ink) 0%,color-mix(in srgb,var(--color-ink) 65%,transparent) 45%,transparent 90%),linear-gradient(0deg,var(--color-ink) 0%,transparent 75%)` | src/components/LaunchBar.tsx:292 | paint |
| `bg-gradient-to-b` | `background-image: linear-gradient(var(--tw-gradient-stops))` | src/components/ProfileSidebar.tsx:106 | paint |
| `blur` | `--tw-blur: blur(8px)` | src/components/ContextMenu.tsx:93 | filter |
| `blur-2xl` | `--tw-blur: blur(var(--blur-2xl))` | src/components/ProfileSidebar.tsx:102 | filter |
| `border-dashed` | `border-style: dashed` | src/components/ImportDialog.tsx:428 | paint |
| `break-words` | `overflow-wrap: break-word` | src/components/ImportDialog.tsx:360 | text |
| `divide-y` | `border-top-width: calc(1px * var(--tw-divide-y-reverse))` | src/components/ConfigEditor.tsx:297 | layout |
| `divide-y` | `border-bottom-width: calc(1px * calc(1 - var(--tw-divide-y-reverse)))` | src/components/ConfigEditor.tsx:297 | layout |
| `duration-300` | `transition-duration: 300ms` | src/components/ImportDialog.tsx:403 | transition |
| `flex-1` | `flex-basis: 0% (from flex: 1)` | src/components/GhVersionDialog.tsx:101 | layout |
| `focus:outline-none` | `outline-style: none` | src/components/ImportDialog.tsx:22 | paint |
| `h-fit` | `height: fit-content` | src/components/LogViewer.tsx:277 | layout |
| `isolate` | `isolation: isolate` | src/components/LaunchBar.tsx:281 | paint |
| `items-baseline` | `align-items: baseline` | src/components/ImportDialog.tsx:218 | layout |
| `list-disc` | `list-style-type: disc` | src/components/ModDepsDialogs.tsx:8 | text |
| `list-none` | `list-style-type: none` | src/components/ui.tsx:327 | text |
| `max-w-[calc(100vw-2rem)]` | `max-width: calc(100vw - 2rem)` | src/components/Toast.tsx:17 | layout |
| `object-[center_35%]` | `object-position: center 35%` | src/components/LaunchBar.tsx:288 | paint |
| `outline-none` | `outline-style: none` | src/components/ui.tsx:113 | paint |
| `overscroll-contain` | `overscroll-behavior: contain` | src/components/ui.tsx:124 | layout |
| `placeholder:normal-case` | `text-transform: none` | src/components/ImportDialog.tsx:338 | text |
| `resize` | `resize: both` | src/components/ContextMenu.tsx:92 | paint |
| `resize-none` | `resize: none` | src/components/ConfigEditor.tsx:286 | paint |
| `select-all` | `user-select: all` | src/components/LaunchBar.tsx:362 | text |
| `tabular-nums` | `font-variant-numeric: var(--tw-ordinal,) var(--tw-slashed-zero,) var(--tw-numeric-figure,) var(--tw-numeric-spacing,) var(--tw-numeric-fraction,)` | src/components/GhVersionDialog.tsx:101 | text |
| `transition-[width]` | `transition-property: width` | src/components/ImportDialog.tsx:403 | transition |
| `transition-[width]` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/ImportDialog.tsx:403 | transition |
| `transition-[width]` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/ImportDialog.tsx:403 | transition |
| `transition-colors` | `transition-property: color, background-color, border-color, outline-color, text-decoration-color, fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to` | src/components/ProfileSidebar.tsx:186 | transition |
| `transition-colors` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/ProfileSidebar.tsx:186 | transition |
| `transition-colors` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/ProfileSidebar.tsx:186 | transition |
| `transition-opacity` | `transition-property: opacity` | src/components/Browse.tsx:353 | transition |
| `transition-opacity` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/Browse.tsx:353 | transition |
| `transition-opacity` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/Browse.tsx:353 | transition |
| `transition-transform` | `transition-property: transform, translate, scale, rotate` | src/components/ui.tsx:438 | transition |
| `transition-transform` | `transition-timing-function: var(--tw-ease, var(--default-transition-timing-function))` | src/components/ui.tsx:438 | transition |
| `transition-transform` | `transition-duration: var(--tw-duration, var(--default-transition-duration))` | src/components/ui.tsx:438 | transition |
| `underline-offset-2` | `text-underline-offset: 2px` | src/components/GamePicker.tsx:403 | text |
| `uppercase` | `text-transform: uppercase` | src/components/ImportDialog.tsx:338 | text |
| `w-fit` | `width: fit-content` | src/components/GithubDialog.tsx:202 | layout |
| `whitespace-pre-line` | `white-space: pre-line` | src/components/ConfigEditor.tsx:323 | text |
| `whitespace-pre-wrap` | `white-space: pre-wrap` | src/components/LogViewer.tsx:290 | text |
| `html` | `height: 100%` | src/assets/main.css:22 | stylesheet |
| `input, textarea` | `user-select: text` | src/assets/main.css:33 | stylesheet |
| `:focus-visible` | `outline: 2px solid var(--color-ember)` | src/assets/main.css:37 | stylesheet |
| `:focus-visible` | `outline-offset: 2px` | src/assets/main.css:37 | stylesheet |
| `@keyframes toast-in` | `(at-rule block)` | src/assets/main.css:62 | animation |
| `@keyframes dialog-in` | `(at-rule block)` | src/assets/main.css:68 | animation |
| `.md` | `color: color-mix(in oklab, var(--color-fg) 90%, transparent)` | src/assets/main.css:76 | stylesheet |
| `.md` | `overflow-wrap: anywhere` | src/assets/main.css:76 | stylesheet |
| `.md` | `> :first-child { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `:is(h1, h2, h3, h4, h5, h6) { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `h1 { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `h2 { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `h3 { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `:is(p, ul, ol, pre, blockquote, table) { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `ul { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `ol { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `li + li { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `a { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `code { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `pre { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `blockquote { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `img { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `hr { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `table { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `:is(th, td) { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
| `.md` | `th { ... } (nested rule)` | src/assets/main.css:76 | stylesheet |
