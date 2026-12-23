# Code signing policy

A code signature shows who published a file, and that nobody changed the file after it was signed.

**Status:** releases are not signed yet. The plan is to use the free service for open source projects described below. Until then, compare the SHA-256 value on the release page with the value of your download.

When signing starts, this line applies to every signed release:

> Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org)

## Team roles

| Role | Who |
|---|---|
| Authors (can change the code) | [tcjewell-tech](https://github.com/tcjewell-tech) |
| Reviewers (check changes from other people) | [tcjewell-tech](https://github.com/tcjewell-tech) |
| Approvers (approve each signed release) | [tcjewell-tech](https://github.com/tcjewell-tech) |

## Rules

- Only the HiResHoarder app and its installer, built from the source code in this repo, are signed.
- An approver approves every signed release by hand.
- Changes from other people are reviewed before they are merged.
- Every team member must use multi-factor authentication on GitHub and SignPath.

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

- **When you scan a web page,** the app connects to that address and to the servers that hold its images. Those servers see your IP address and the app's name and version, like with any download.
- **When you choose a folder on your PC,** its images stay on your PC.
- **The app has no** account, ads, usage tracking or automatic update check.
- **Your settings** (output folder, format, and the Recycle Bin choice) are saved only on your PC.

The app shows its window with Microsoft Edge WebView2, which is part of Windows on most PCs. If it is missing, the installer downloads it from Microsoft. WebView2 can send data to Microsoft. See [data and privacy in WebView2](https://learn.microsoft.com/microsoft-edge/webview2/concepts/data-privacy).

## Uninstall

Open Windows **Settings**, then **Apps**, then **Installed apps**. Find HiResHoarder and choose **Uninstall**.

## Report a problem

If you think a release is unsafe or breaks this policy, [open an issue](https://github.com/tcjewell-tech/hireshoarder/issues). For a file signed with a SignPath Foundation certificate, you can also [report it to SignPath](https://signpath.org/terms).
