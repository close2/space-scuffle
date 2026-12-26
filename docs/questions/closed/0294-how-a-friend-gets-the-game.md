# Q0294: How does a friend get the game?

- **Asked:** 2026-12-26
- **Blocking:** no
- **Default until answered:** (a); nothing is uploaded

## Question

A friend without the repository plays from a zip archive made by `tools/package/package.py`. The Windows one weighs
859 MB, of which 743 MB are the clips of the video look. A package runs only on the kind of system it was made on.

**First, a fact you may not expect:** the repository `close2/space-scuffle` is **public**. Anybody can read its code
and take its assets today. If you meant it to be private, change that first; it changes (b).

- **(a) You make the package, with one command on each system (recommended).** On Windows
  `python tools\package\package.py`, on Linux and macOS `python3 tools/package/package.py`. That computer needs Git,
  Rust (rustup; on Windows also the Visual Studio Build Tools with "Desktop development with C++") and Python 3.9 or
  later. You then pass the zip on as you would any large file. The catch: a Windows package needs a Windows computer,
  yours or your friend's.
- **(b) GitHub makes the Windows and macOS packages and keeps them as downloads of the run** (workflow artifacts).
  GitHub's documentation: "People who are signed into GitHub and have read access to a repository can download
  workflow artifacts." For a public repository that is **everybody with a GitHub account**, and your friend needs one.
  It costs nothing: standard runners are free for public repositories, and GitHub's billing page counts artifact
  storage only for private ones. A download is kept for 90 days. A run takes about an hour of the runners your other
  repositories use. Were the repository private, the storage would count against the account's allowance, which
  artifacts share with GitHub Packages (500 MB on Free, 1 GB on Pro: one package is already more than Free holds),
  and your friend would have to be a collaborator.
- **(c) A small package without the video look**, about 116 MB with the still pictures and the 3D models. It needs
  work first: the game must start without the clips and not offer that look. Your friend could then not choose all
  looks. It combines with (a) or (b).

I recommend (a) if you or your friend have a Windows computer to build on. If neither has one, say (b): it is the only
way here that gives a Windows package without one, and it adds only the finished program to what is public already.

**What your friend on Windows meets either way:** the game is not signed, so Windows warns before the first start,
and a computer with Smart App Control switched on refuses it altogether. `README.txt` in the package says what to
click. Signing would remove this and costs money; tell me if you want that looked into.

## Answer

(b) GitHub builds the Windows and macOS packages and keeps them as workflow artifacts for download (2026-12-26).

## Resolution

Done in the commit that moves this file: a run of `.github/workflows/client-platforms.yml` on `main` keeps the two
packages that passed its checks as downloads for 90 days (input `upload`, on unless switched off). No release, no tag,
no other host, no change of visibility. How a friend downloads is in `docs/guides/play-with-a-friend.md` and in the
package's `README.txt`.
