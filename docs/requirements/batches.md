# Batches and results

> Status: **Approved** (owner, 2026-12-17)

This file covers **batches**: adding source images, where each output puts
its **results** and what it names them, the checks made before a run, and
running a profile on a batch, with progress, cancelling, failures and the
summary. It is MVP area 6,
[Batches and results](../product/mvp.md#6-batches-and-results-req-batch).
Profiles and outputs are [REQ-PROF](profiles.md). The controls (drag and
drop, the file dialog, the confirmation, the progress bar) are REQ-UI
(MVP step 5); this file says what they do, and step 4 drives it from the
CLI ([REQ-CLI-007](cli.md#req-cli-007-run)).

Points marked _(My call.)_ come from the MVP with that mark or were decided
while writing this file. No criterion here needs an HDR display.

## REQ-BATCH-001: Adding source images

The user adds **files** and **folders** to the batch, from a file dialog or
by drag and drop (REQ-UI).

- A **folder** adds the supported files directly inside it, not those in its
  subfolders (MVP, out of scope), in **natural order** of their file
  names, ignoring letter case: a run of digits is compared as a number, so
  `image-9.jpg` comes before `image-10.jpg`, and `image-09.jpg` before
  `image-10.jpg`. Names whose numbers are equal but written differently
  (`image-9.jpg`, `image-09.jpg`) are ordered by the fewer leading zeros
  first. (Owner decision for natural order, 2026-12-17; _my call_ for
  leading zeros.) Files that aren't in a supported format are skipped without an
  error; the core tells how many were skipped. _(My call.)_
- A **file** that isn't in a supported format is not added, and the user is
  told its name and the reason (REQ-FMT-001). _(My call.)_
- Whether a file is supported is decided by its content, as REQ-FMT-001
  says, when it is added; the image itself is decoded only when it runs.
- A file already in the batch is **ignored**. Two paths are the same file
  when they resolve to the same file on disk (on Windows, ignoring letter
  case). _(My call.)_
- The batch keeps the order in which images were added; a run follows it.
- The user can **remove** images from the batch, or clear it.
- The batch isn't saved: it is empty when the app starts. _(My call.)_

**Acceptance criteria**

- **AC-BATCH-001.1** Adding the folder `samples` adds `android.jpg`,
  `android2.jpg`, `fh.png` and `settings.png` in that order, nothing from
  its subfolders, and reports one file skipped (`README.md`).
- **AC-BATCH-001.2** Adding a text file named `bad.jpg` adds nothing and
  reports `bad.jpg` as not supported, with REQ-FMT-001's reason.
- **AC-BATCH-001.3** Adding `samples/fh.png`, then the folder `samples`,
  then `samples/./fh.png` gives a batch of four images with `fh.png` first;
  on Windows, `samples/FH.PNG` is also ignored.
- **AC-BATCH-001.4** Removing `fh.png` from that batch leaves the other three
  in their order.
- **AC-BATCH-001.5** Adding a folder holding copies of S14 named
  `image-10.png`, `Image-9.png`, `image-09.png`, `image-1.png` and
  `image-100.png` adds them in the order `image-1.png`, `Image-9.png`,
  `image-09.png`, `image-10.png`, `image-100.png`.

## REQ-BATCH-002: File name pattern

Each output has a **file name pattern**, which gives its results' file names
without the extension. The extension comes from the format (`.png`, `.jpg`,
`.jxl`, `.avif`, `.webp`, REQ-FMT-005). The default pattern is
`{name}-{output}`, the naming of the CLI's `convert` (REQ-CLI-003). _(My
call.)_

| Token | Is replaced by |
| --- | --- |
| `{name}` | the source image's file name without its extension (`photo.final` for `photo.final.png`) |
| `{output}` | the output's name |
| `{width}` | the result's width in pixels |
| `{height}` | the result's height in pixels |

The result's size is the size REQ-SIZE-002 gives, worked out from the source
image's header without decoding it. _(My call.)_

A pattern is 1–100 characters. It is **invalid**, as an error that names the
output and the pattern, when it has an unknown token (`{date}`), a `{` or `}`
outside a token, or any character an output name may not have
(REQ-PROF-002), which includes `/` and `\`: folders go in the folder setting.
_(My call.)_

A file name that comes out empty, longer than 250 bytes with its extension,
or ending with a dot or a space fails that result with the reason
(REQ-BATCH-007), since it depends on the source's name. 250 bytes leave room
for the `.part` of the temporary file (REQ-BATCH-005) within the 255 that
file systems accept. _(Owner decision, 2026-12-18.)_

**Acceptance criteria**

- **AC-BATCH-002.1** For S7 (`fh.png`) and an output `thumb` with AVIF and a
  long edge of 1000, the default pattern gives `fh-thumb.avif` and
  `{output}/{name}_{width}x{height}` is an error; `{name}_{width}x{height}`
  gives `fh_1000x563.avif`.
- **AC-BATCH-002.2** For S10 rotated (stored 3072×4080, orientation 6) with
  the same output, `{width}x{height}` gives `1000x753.avif`: the upright
  size.
- **AC-BATCH-002.3** The patterns `{date}`, `{name`, `a}b`, `a:b` and an
  empty pattern are each an error that names the output and the pattern.
- **AC-BATCH-002.4** For `photo.final.png`, `{name}` gives `photo.final`.

## REQ-BATCH-003: Folder

Each output has a **folder** where its results go:

- **Relative** (the default kind): relative to the source image's own
  folder, for example `web/thumbs` or `../export`. Empty, the default, means
  the source image's folder itself. _(My call.)_
- **Absolute**: `D:\Export` or `/home/me/export`, the same for every source
  image.

Both `/` and `\` separate folders on Windows; on Linux only `/` does.
Missing folders are **created** when the first result is written into them.
A folder that can't be created fails the results that go into it
(REQ-BATCH-007). There are no tokens in folders in the MVP. _(My call.)_

**Acceptance criteria**

- **AC-BATCH-003.1** With the folder `web/thumbs`, the result of
  `<tmp>/a/fh.png` is `<tmp>/a/web/thumbs/fh-thumb.avif`, and the folders
  `web` and `thumbs` are created.
- **AC-BATCH-003.2** With an empty folder, the result is
  `<tmp>/a/fh-thumb.avif`.
- **AC-BATCH-003.3** With the absolute folder `<tmp>/out`, sources from
  `<tmp>/a` and `<tmp>/b` both write into `<tmp>/out`.

## REQ-BATCH-004: Checks before a run

Before anything is written, the core works out every result's path and
checks the run. These stop the run, with every problem listed, and nothing
is written: _(My call for the list; the MVP's for collisions.)_

1. The batch is empty.
2. An output is invalid (REQ-PROF-003) or its pattern is (REQ-BATCH-002);
   each problem names the output and the setting.
3. **Collisions:** two results would get the same path. The error lists
   each path with the source images and outputs that would write it.
4. A result's path is the path of a **source image** in the batch, which a
   run would overwrite: source images are never changed (glossary "Source
   image").

Paths are compared as files on the platform: ignoring letter case on
Windows, exactly on Linux. _(My call.)_

A source image whose header can't be read is not a reason to stop the run:
its results fail in the run, with the reason (REQ-BATCH-007).

**Existing results.** When no problem stops the run, but results already
exist, the user is asked once for the whole run (brief §6, owner decision;
_my call_ for the three choices):

- **Overwrite** them;
- **Skip** them: each result that exists when its turn comes isn't written;
- **Cancel** the run.

The question says how many results exist and lists them.

The checks read only headers, so that they take a short time for a large
batch: under 5 seconds for 500 source images and 3 outputs on the owner's
machine. _(My call; not measured yet, the plan's first measurement
confirms or changes it.)_

**Acceptance criteria**

- **AC-BATCH-004.1** Running a profile on an empty batch is an error, and
  nothing is written.
- **AC-BATCH-004.2** A profile whose two outputs are both PNG with the
  pattern `{name}`, run on `fh.png`, stops with a collision listing the
  path and both outputs; nothing is written, and no folder is created.
- **AC-BATCH-004.3** On Windows, outputs with patterns `{name}-A` and
  `{name}-a` collide; on Linux they don't.
- **AC-BATCH-004.4** An output PNG with pattern `{name}` and an empty
  folder, run on a copy of `fh.png`, stops because it would overwrite a
  source image; the source is unchanged.
- **AC-BATCH-004.5** For the run of AC-BATCH-005.1, with one of its four
  results already on disk, the check
  reports that one result exists and names it; nothing is written before
  the answer.
- **AC-BATCH-004.6** The checks on 500 copies of S10 with three outputs take
  under 5 seconds on the owner's machine. _(A measurement, not a test.)_

## REQ-BATCH-005: Running

Running a profile on the batch writes **every output for every source
image** (vision goal 3): source images in the batch's order, and for each,
the outputs in the profile's order. The core processes **one source image
at a time, with all threads** (D-1.7), and decodes each source image once
for all its outputs.

Each result is written to a temporary file next to its place (`<path>.part`)
and renamed when it's complete, so a cancelled or failed result never leaves
a partial file (the core's `write_atomically`). A `.part` file left by a
crash is overwritten by the next run. _(My call.)_

**Progress.** While a run goes, the core reports the source image it is on
and its position (3 of 40), the output it is writing, and the number of
results finished out of the total. _(From the MVP; the counts are my
call.)_

Source images are never changed (glossary "Source image").

**Acceptance criteria**

- **AC-BATCH-005.1** A profile with outputs `thumb` (AVIF, long edge 1000)
  and `full` (JPEG), run on `android2.jpg` and `fh.png`, writes the four
  results, in the order android2-thumb, android2-full, fh-thumb, fh-full,
  each equal to the result `convert` writes with the same settings.
- **AC-BATCH-005.2** The progress reported for that run counts results 1 to
  4 out of 4 and images 1 and 2 out of 2, in order, ending at 4 of 4.
- **AC-BATCH-005.3** After the run, no `.part` file is left and every source
  image's bytes are unchanged.

## REQ-BATCH-006: Cancelling

The user can **cancel** a run. The core finishes the result it is writing,
keeps it and every earlier result, and writes no more. _(My call, from the
MVP.)_

**Acceptance criteria**

- **AC-BATCH-006.1** Cancelling the run of AC-BATCH-005.1 while the second
  result is written leaves exactly the first two results, with no `.part`
  file, and the summary counts 2 written and 2 not run.

## REQ-BATCH-007: Failures and the summary

A failure doesn't stop the run: _(My call, from the MVP.)_

- A **source image** that fails (gone since it was added, damaged, not
  supported after all) fails all its results, with the reason, and the run
  carries on with the next one.
- A **result** that fails (an encoder error, a size the format can't hold,
  a file name that can't be made, a folder that can't be created or
  written) is reported with the reason; the other outputs of that source
  image carry on.

At the end, a **summary** gives the number of results **written**,
**skipped** (they existed, REQ-BATCH-004), **failed** and **not run**
(cancelled), and lists each failed result with its source image, output and
reason.

**Acceptance criteria**

- **AC-BATCH-007.1** A batch of `fh.png` and `android2.jpg`, with
  `android2.jpg` replaced by a text file after it was added, writes
  `fh.png`'s results and fails both of `android2.jpg`'s with the reason; the
  summary counts 2 written and 2 failed.
- **AC-BATCH-007.2** A profile with a WebP output and a PNG output, run on a
  PNG 16400 pixels wide made by the test, fails the WebP result with the reason of
  REQ-FMT-005 and writes the PNG.
- **AC-BATCH-007.3** In the run of AC-BATCH-005.1, with one of four results
  existing and **Skip** chosen,
  the summary counts 3 written and 1 skipped, and the existing file is
  unchanged; with **Overwrite**, 4 written.

## Open questions

- **Tokens in folders** (`{output}` as a folder name): left out of the MVP.
  Not blocking.
- **Stopping a run** when every result fails the same way (a full disk, a
  read-only folder), instead of trying every one: the MVP carries on. Not
  blocking.
- **Results written outside the user's files in the Flatpak** (an absolute
  folder in `/mnt`): depends on the Flatpak's file access, REQ-PKG. Not
  blocking.
