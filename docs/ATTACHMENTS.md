# Attachments and images

You can give a local session screenshots and other files, as in Claude's cloud sessions.
Images that the session writes or refers to are shown as previews below its terminal.

## Attach a file

You can attach files only to a **local session that runs in this Neil**. A cloud session
runs on another machine, so it cannot read your files.

There are three ways to attach a file:

| Way | How |
|---|---|
| Drag and drop | Drag files from your file manager onto the session's terminal. A dashed frame shows where you can drop them. |
| Paste an image | Copy an image (for example, a screenshot), click the terminal and press `Ctrl+Shift+V` (`Cmd+V` on macOS). If the clipboard holds no image, Neil pastes the text as usual. |
| File picker | Open the palette (`Ctrl+K`) and choose **Attach files to the next message…**. **Attach the clipboard image** is in the palette too. |

### In the terminal UI (lanes)

In the **Activities** lane, select a running local session:

| Key | What it does |
|---|---|
| `@` | Opens "Attach file…": type or paste a path (several paths, one per line). |
| `Ctrl+V` | Attaches the clipboard image. |
| `Ctrl+g @` / `Ctrl+g v` | The same two, while the session's terminal has the keys. |

The Details lane shows how many files are staged. They go out with your next `Enter` in that
session, as described below. If the clipboard has no image, or no clipboard helper is
installed (`wl-clipboard`, `xclip`), Neil says so and you can press `@` and type a path.
Neil does not read the clipboard through the terminal (OSC 52). A cloud session takes no
attachment here; `o` opens it on claude.ai. An opencode session gets every file as an
`@path` mention (images too); this is not verified against a real opencode yet.

After you attach a file, Neil confirms it with a message at the bottom of the window:


Each file gets a chip above the terminal, with a small preview for images. Click `×` on a chip
to remove the file before you send it.

When you press `Enter` in the terminal, Neil first types the paths of the staged files on the
Claude prompt line, then sends your `Enter`. The chips then disappear. Neil gives the paths to
the claude CLI as follows:

- An image goes as its path. The CLI reads it as an image (`[Image #1]`).
- Any other file goes as an `@path` mention. The CLI reads it into the conversation.

Limits:

- 25 MB per file.
- 10 files per message.
- Image previews for PNG, JPEG, GIF, WebP and SVG.

### Where the files go

Neil copies each file to `<data_dir>/attachments/<session>/`. The default `data_dir` is
`~/.local/share/neil`. The copy is never in the session's repository, so other people on the
repository never see it in their checkout. Neil changes file names to letters, digits, `.`,
`-` and `_` only, so a name cannot break the prompt line. When you remove a chip, Neil deletes
its copy. Neil deletes attachment folders that are older than 30 days.

## Images in the output

When the session's screen shows the path of an image file, Neil shows a preview of that image
below the terminal. This includes:

- A plain path, for example `Saved out/chart.png`.
- A markdown image, for example ``.

Neil reads a relative path from the session's folder. The strip keeps the 12 newest images of
each session. Click a preview to open a larger view. Press `Esc` or click again to close it.


Neil shows only files on this machine. It never loads a URL, so a link in the output cannot
make Neil connect to a server.

## Performance and safety

- Neil reads, copies, decodes and deletes files on background threads. The window never waits
  for a file.
- Neil decodes an image only once. It keeps a small preview (at most 160 px) and a large view
  (at most 1600 px) in `<data_dir>/thumbs/`. A new file name in the cache follows each change
  to an image, so a preview is never out of date.
- Neil does not decode an image that is larger than 40 MB or that has more than 16384 pixels
  on one side. This prevents a decompression bomb from using all your memory.
- A clipboard helper reads the clipboard image: `wl-paste` (Wayland), `xclip` (X11) or
  `pngpaste` (macOS). Neil starts it without a shell and stops it after a short timeout.
- Neil does not read API keys or tokens for this feature, and it sends nothing over the
  network.

## Limits of this version

- A path that the terminal wraps over two lines is not found.
- Neil looks for image paths only on the screen that is on show. An image path that went into
  the scrollback before you selected the session is not found.
- If a Claude menu (for example, a permission question) is open when you press `Enter`, the
  paths go to that menu and the CLI ignores them. Remove the chips first, or answer the menu
  before you press `Enter` with staged files.
