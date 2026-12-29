# M5, part 1: the beta — design

Status: read by a builder, waits for the owner's approval.
Parent: [KarUI design](2026-12-20-karui-design.md), §6a (rollout) and §7, milestone 5. Before it: [M4 results](../../results/m4.md).

## 1. Intent

KarUI HML works, updates itself and can go back, but nobody uses it. This part puts it in the hands of the owner's friends, as an
opt-in beta, while everybody else stays on Electron. It should show what tests can't: how it feels to use every day, and what breaks on
other people's computers. Moving everybody is part 2, with its own design, made with what the beta teaches.

HML has few users: 1.12.3 was downloaded 21 times for Windows and 16 times for Linux. So the beta proves something only if a few
known people really use it and are asked. HML reports nothing by itself, and that stays so.

**Goals**

- Friends can install KarUI HML from HML's normal release page, on Windows and Linux, and get updates.
- What a friend would trip over at once is fixed first.
- Everybody else's HML is updated safely by the same release.
- The owner tries the exact files before anybody else gets them.

**Non-goals:** the switch for everybody; proxy support; the unexplained 70 ms at launch; macOS on KarUI; a channel setting in HML; telemetry;
a second app; other known gaps, unless the trial or a friend shows that one hurts.

**What would make it a failure:** a friend loses settings, mods or logins; somebody who didn't choose the beta gets KarUI; an Electron user's
update breaks because of the beta.

## 2. Decisions

The owner's:

- Friends use the beta.
- It comes as a normal HML release with an extra KarUI download (§3).
- What has to be true before everybody moves is Claude's call (§7).
- Performance goals have some room ("reasonable wiggle").
- Every push, tag, release and merge to HML's `main` still needs the owner's OK.

## 3. Approaches

1. **A normal HML release that also carries KarUI (chosen).** M4 built and tested this: three channels, with the default one on Electron. Updates and
   the way back work as they are. Its price: the Electron build that everybody gets is made by the new packager too, so it must be tested as carefully.
2. **A separate pre-release on GitHub.** Nobody else is touched. But electron-updater and the rescue look at the newest normal release, so both
   would need new code that is thrown away after the beta.
3. **Files sent to friends.** Quickest, but without updates, the riskiest part.

## 4. What changes in KarUI

### 4.1 Scrollbars

A scrolling box shows no scrollbar, and its content is 10 px wider than in Chromium.

- KarUI draws a scrollbar in every box with `overflow: auto` or `scroll`, vertical and horizontal, `<textarea>` and `<select>` lists included.
- **Look and space as HML's CSS says.** The style compiler reads the unqualified `::-webkit-scrollbar` (`width`, `height`) and
  `::-webkit-scrollbar-thumb` (`background`, `border-radius`, a transparent `border` with `background-clip: content-box`). For HML that is a
  10 px gutter and a rounded thumb of 4 px in the `line` colour, which follows the theme. Other `::-webkit-scrollbar` rules are still reported as ignored.
- An app without these rules gets KarUI's own plain scrollbar of the same size.
- With `auto` the gutter takes space only while the content overflows; with `scroll` always. That space can make content wrap and
  so overflow. The layout must settle as Chromium's does, and never flicker between the two.
- **Use:** drag the thumb; a click in the track moves by a page towards it, and holding it repeats. The page's `scroll` events come as for the wheel.
  The scrollbar doesn't take focus, select text, or pass its clicks to what is under it. The thumb is never shorter than 20 px.
- The wheel and the keyboard work as now. `scrollbar-width`, `scrollbar-color`, `scrollbar-gutter` and buttons at the ends aren't covered.

Proof: the two ignored `*_scrollbar_gutter` parity tests pass and are no longer ignored. New tests cover both axes, dragging, the track, content that
starts and stops overflowing, and a box inside another. A picture beside Electron's of the Settings dialog and the log list. M3's scroll bench doesn't
get worse by more than its noise.

### 4.2 The way back checks who signed

On Windows the rescue accepts an installer that anybody validly signed.

- It compares the signer with `publisherName` in the installed app's `app-update.yml`, with electron-updater 6.8.9's rules. Another signer is
  refused like a wrong checksum: nothing is installed, and the user gets the release page's address.
- An installed app whose `app-update.yml` has no `publisherName` keeps today's check, as electron-updater does.
- Neither the message nor any log names the signer or the expected publisher. Workflows print only the signature's status.

Proof: the update chain's test certificate as the expected publisher is accepted; the same installer with another expected publisher is refused; no
output has either name.

### 4.3 A message when KarUI won't start (Linux)

Only Linux has this case; on Windows a second launch hands over or takes the lock. When another KarUI still has the data folder and can't be ended safely, the launch ends with a line on stderr that nobody sees.

- A launch with a window shows a dialog: "HML is still closing. Close it and start HML again." It uses the app's display name and the dialog
  that a launch after an update already has.
- Commands (`--cli`, `--headless`) keep the line on stderr. The exit code doesn't change.
- If the other process ends while the launch decides, the launch goes on instead of refusing.

### 4.4 KarUI's first release

HML's release downloads KarUI from the KarUI GitHub release `v<version>`, checked against a pinned sha256. There is none yet.

- A release workflow, started by hand with the number of a CI run, publishes **the archives that this run made**, for Linux and Windows, with their
  sha256 in the notes, and makes the tag `v<version>` on the run's commit. It has to be the run that HML pinned and tested in its signed run: another run of
  the same commit can give other bytes. It refuses if the run isn't green, its commit isn't on `main`, or an archive has another version.
  Nothing is rebuilt.
- The first version is **0.4.0**, which HML's `karui.json` names already.
- A published version is never replaced; a fix gets a new number.
- **Licences.** KarUI's programs contain other people's libraries (GPUI, SpiderMonkey, ICU, the Rust crates, the npm packages in the runtime), and
  their licences ask for their text to come along. The archive and every packed app get a file with these texts, made from the locked
  dependencies. CI fails if a dependency has no licence that is on a list of accepted ones. Electron's build keeps Electron's own files.

## 5. What changes in HML

All on the `karui` branch, on both engines unless it says otherwise.

- **Settings:** "Download pages in my browser" is hidden on KarUI, where pages always open in the browser.
- **Which build is it?** Where HML shows its version, KarUI's says "KarUI beta" after it, so that a friend's report names the engine.
- **README:** a short "Try the KarUI beta" section: what it is, which file to download for each system, that settings and mods stay, how to go back (install the
  `hml-electron` file). On Linux the new AppImage takes the old one's place: download it, delete the old file, start the new one, in both directions.
  Then HML points its Nexus links and `hml` command at the new file, as it does today when the old one is gone. Two copies side by side aren't supported.
  It also says where to report a problem (HML's GitHub issues, or the owner directly).
- **Release page:** the notes name the normal downloads first and the beta apart from them, as every release now has three files per system.
- **`release.yml`** uses all its actions by commit. Today only the `build` job does; `test`, `draft`, `build-mac` and `publish` don't, and one of
  `build-mac`'s gets the signing certificate.
- **The owner's OK before publishing.** The job that publishes a release waits for the owner's approval on GitHub (a protected environment). Until
  then it is a draft that only the owner can see. It applies to every HML release, and can be taken out again after the beta.
- **`karui.json`** pins KarUI 0.4.0's two archives. `defaultEngine` stays `electron`.

## 6. The update everybody gets

During the beta, everybody on 1.12.3 gets an Electron HML that the new packager made. The update chains test 1.12.3 to KarUI, and KarUI to Electron, but not
this step.

- A new case on both systems, `stays-on-electron`: 1.12.3 updates on the default channel to the new Electron build, by restart and by quitting, then to
  a later one. Settings, profiles, mods, secrets, links, shortcuts and file names are checked as in the other cases, and no KarUI file is installed.
- A second new case on Linux, `by-hand`: a downloaded KarUI AppImage takes the place of a published 1.12.3 as the README says, and back with the `hml-electron`
  file. Data, links and the `hml` command work after each.
- The contents of the new Electron build are compared with the published 1.12.3's, and every difference is explained: files, Electron's version, fuses,
  the installer's settings.
- macOS keeps its own build and its workflow job. Its update files must be the same in kind as 1.12.3's.

## 7. Order, and who does what

1. KarUI's changes (§4), then HML's (§5) and the new chain cases (§6). Both CIs green; a signed test run with every case.
2. **With the owner's OK:** KarUI `v0.4.0`. HML pins it, `karui` takes in what `main` gained, and is merged to `main`.
3. **With the owner's OK:** the tag for HML 1.13.0. It builds and signs, then waits as a draft. Claude reads the logs of `release.yml`'s first real run, for the
   publisher's name above all, and checks every file on the draft.
4. **The owner's trial,** from the draft's files: the Electron build on one computer, then KarUI, on Linux and on a real Windows 10 or 11 PC. A
   checklist of about 20 minutes per system: install over 1.12.3, own profiles and mods there, start a game, install and update a mod, a Nexus link,
   sync, Settings, the logs, quit and start again, go back to Electron by hand. A draft isn't public, so two things can't work yet, and the checklist says so:
   KarUI's update check reports an error, and the rescue's "Install the Electron version" ends in its failure message. Seeing that dialog and
   message is enough here.
5. **The owner approves:** 1.13.0 is published. **Before any friend is told,** the rescue installs Electron from the real release once on each system, by a
   real click, and an installed 1.12.3 updates itself to 1.13.0. Then the owner tells the friends, with a text that Claude drafts.
6. A small 1.13.1 within about a week, with the first fixes, so that everybody in the beta gets a real update. It is KarUI's first from GitHub.

A problem in step 4 is fixed under a new version; nothing was public. After step 5, KarUI users can be moved back with a release that sets
`karuiChannelEngine` to `electron` (HML's `docs/RELEASING.md`).

**The bar for part 2** (Claude's call):

- At least three friends used it for two weeks, with both systems among them, and each got an automatic update.
- Nobody lost settings, mods or logins, and no crash is left unfixed.
- Whoever went back to Electron said why, and that is fixed.
- The parity bench on both systems, against Electron from the same HML commit: scrolling and typing no worse beyond noise, memory at most half, launch at
  most 10% slower.
- Updates and the rescue work through a proxy.

## 8. Risks

- **The release reaches everybody, not only friends.** That is what §6, the draft and the owner's trial are for.
- **`release.yml` has never run as it is now.** It fails before publishing, not after: a failed job leaves a draft.
- **Scrollbars touch layout in every scrolling box** and could cost speed. The parity tests and the bench are the check; if the gutter can't settle
  cheaply, drawing the thumb over a gutter that is always there in overflowing boxes is the fallback.
- **Few testers.** Two quiet weeks prove little if nobody opened HML, so the friends are asked, not only listened to.

## 9. Left to the builder

- How the scrollbar is drawn and how the layout settles.
- The tool that collects licences, and the list of accepted ones.
- The words of the README section and of "KarUI beta", within HML's style.
- The order of the changes in §4 and §5.
