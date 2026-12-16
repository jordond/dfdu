---
title: Configuration
description: "Set dfdu's defaults in a TOML file instead of passing the same flags every time."
---

dfdu reads defaults from `config.toml` in its configuration directory, next to your [rules](/docs/rules/) and [themes](/docs/themes/):

| Platform     | File                                                              |
| ------------ | ----------------------------------------------------------------- |
| macOS, Linux | `~/.config/dfdu/config.toml` (or `$XDG_CONFIG_HOME/dfdu/config.toml`) |
| Windows      | `%APPDATA%\dfdu\config.toml`                                      |

You don't need one. To start with every setting listed and commented out:

```sh
dfdu config init     # write the file; --force replaces an existing one
dfdu config path     # print where it is
dfdu config show     # print every setting in force and where it comes from
```

For example, to enter other disks by default and have permanent deletes ask for the word once:

```toml
[scan]
cross-mounts = true

[browse]
confirm-delete = "once"
```

## Settings

### `[scan]`

Used by the browser, the desktop app, and `dfdu scan`, `report`, `diff`, `dupes` and `export`, JSON output included.

| Key            | Default | Flags                                         |                                  |
| -------------- | ------- | --------------------------------------------- | -------------------------------- |
| `cross-mounts` | `false` | `--cross-mounts`, `--no-cross-mounts`, `-x`   | Enter other local filesystems    |
| `network`      | `false` | `--network`, `--no-network`, `-x`             | Enter network filesystems        |

`dfdu clean` ignores both, so a setting made for browsing never widens what a scheduled `dfdu clean --yes` deletes. Pass the flags to it instead.

`dfdu diff` compares scans made with the same mount options, so changing these starts a new history for a folder.

### `[browse]`

The browser, in the terminal and in the desktop app.

| Key              | Default    | Flags                              |                                                                             |
| ---------------- | ---------- | ---------------------------------- | --------------------------------------------------------------------------- |
| `read-only`      | `false`    | `--read-only`, `--no-read-only`    | Never delete anything. `dfdu clean --yes` and `dfdu recover --yes` refuse too |
| `confirm-delete` | `"always"` | `--confirm-delete`                 | When a permanent delete asks for the word: `"always"` or `"once"`             |
| `size`           | `"disk"`   |                                    | `"disk"` or `"apparent"`                                                    |
| `sort`           | `"size"`   |                                    | `"size"`, `"name"`, `"items"` or `"modified"`                               |
| `hidden`         | `true`     |                                    | List hidden files                                                           |
| `history`        | `true`     | `--history`, `--no-history`        | Record scans and show what grew                                             |
| `cache`          | `true`     | `--cache`, `--no-cache`            | Open the last scan of a folder at once                                      |
| `rules`          | `true`     | `--rules`, `--no-rules`            | Classify files with the cleanup rules                                       |
| `dupes-min-size` | `"1M"`     |                                    | Leave smaller files out of the Duplicates view                              |

The flags are `dfdu`'s. The desktop app has `--read-only`, `--no-rules` and `--no-config`.

### `[tui]`

The browser in the terminal only. The desktop app keeps the theme you choose in its menu.

| Key          | Default     | Flags                    |                                                                        |
| ------------ | ----------- | ------------------------ | ---------------------------------------------------------------------- |
| `theme`      | `"auto"`    | `--theme`                | A built-in [theme](/docs/themes/) or the name of a theme file          |
| `color`      | `"auto"`    | `--color`                | `"never"`, `"16"`, `"256"` or `"truecolor"`                            |
| `bars`       | `"unicode"` | `--bars`                 | `"unicode"` or `"ascii"`. When set, it wins over the theme file        |
| `mouse`      | `true`      | `--mouse`, `--no-mouse`  | Capture the mouse                                                      |
| `columns`    | `"items"`   |                          | `"items"`, `"modified"` (items and the date) or `"none"`               |
| `animations` | `true`      |                          | Animate rows and bars                                                  |

## Typing `delete` once

With `confirm-delete = "once"`, the first permanent delete asks you to type `delete`. Later ones still open the dialog with the items and their total size, but `y`, or the Delete button in the desktop app, is enough. This lasts until you close dfdu, also when you rescan or go to another folder. In the desktop app, another computer or an administrator's scan asks again.

dfdu still asks for the word every time:

- for 50 GiB or more,
- for a folder that is still being scanned,
- when the scan runs as root or as an administrator. This includes a `--remote` host you log in to as root.

## What wins

A flag wins over an environment variable (`NO_COLOR`, `FORCE_COLOR`), which wins over the file. The exception is `DFDU_CACHE=0`, which turns the cache off whatever the file or `--cache` says.

`--no-config` ignores the file. Put it after the command's name: `dfdu scan --no-config`. Use it in scripts whose results must not depend on your settings. `DFDU_CONFIG=FILE` reads another file, and an empty `DFDU_CONFIG` reads none.

## Mistakes in the file

An unknown key or a wrong value stops every command that reads the file, with exit code 2 and what is wrong. Only the browser looks for the theme `theme` names. A misspelt `read-only` must not leave deleting on. The desktop app opens read-only and says what is wrong.

An older dfdu refuses keys it does not know, so update all your machines before sharing a file that uses new ones.
