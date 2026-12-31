## Sue itself (bins/sue): the window, opening and saving files and
## projects, and the messages about them.

## runtime.rs

could-not-save-the-rice = Could not save the settings: { $error }
quit-sue = Quit Sue?
cancel = Cancel
settings-error = Settings: { $error }
unknown-command = Unknown command { $other }
folder = Folder: { $dir }
cannot-open-the-folder = Cannot open the folder: { $error }
link = Link: { $link }
cannot-open-the-link = Cannot open the link: { $error }
file = File: { $path }
cannot-show-the-file = Cannot show the file: { $error }
open-file = Open File
cannot-save = Cannot save { $value }: { $error }
export-failed = Export failed: { $error }
nothing-asked-file = Nothing asked for a file to { $other }
choosing-files-needs-desktop-window = Choosing files needs the desktop window
cannot-choose-a-file = Cannot choose a file: { $why }
save-project = Save Project
untitled-sue = Untitled.sue
sue-project = Sue project
opened = Opened { $value }
it-is-a-folder = it is a folder
over-mib-limit-io-max-ingest = it is { $value }, over the { $limit_mib } MiB limit
cannot-open = Cannot open { $name }: { $reason }
no-studio-tool-opens-yet = No studio or tool opens { $name } yet
there-no-audio-device-mode = there is no audio device in this mode
audio = Audio: { $error }
cannot-read = Cannot read { $path }: { $error }
rice-file-has-error = The settings file has an error: { $error }
rice-file-matches-what-sue-shows = The settings file matches what Sue shows
reload-default-suerice = Reload default.suerice
reloaded-values-from-disk = Reloaded { $count } values from disk
reload-failed = Reload failed: { $error }
export-rice = Export Settings

## runtime.rs

could-not-keep-unsaved-work = Could not keep the unsaved work: { $error }
that-unsaved-work-is-gone = That unsaved work is gone
cannot-recover = Cannot recover { $title }: { $error }
recovered-save-keep = Recovered { $title }; save it to keep it{ $value }
discarded = Discarded { $title }
cannot-discard = Cannot discard { $title }: { $error }
cannot-bring-back = Cannot bring the discarded work back: { $error }
cannot-remember-the-recent-files = Cannot remember the recent files: { $error }
opened-2 = Opened { $value }{ $value2 }
the-work-before-is-kept = ; the unsaved work before it is on Sue START

## Named project recovery points

recovery-failed = Recovery could not finish. { $error }
recovery-busy = Wait for the current project write to finish and try again.
recovery-empty = Create or open a project first.
recovery-preview = Finish the current edit before creating a recovery point.
recovery-transfer = Creating recovery point “{ $name }”
recovery-stopped = The recovery job stopped.
recovery-invalid = Choose an available recovery point.
recovery-existing = Choose a new file name. Sue keeps existing files intact.
recovery-extension = Choose a name ending in .sue.
recovery-copy-title = Save Recovery Point as a New Project
recovery-copy-file = Recovered.sue
recovery-created = Created recovery point “{ $name }”.
recovery-partial = Created recovery point “{ $name }”. Sue could not remove older points. { $error }

## update.rs: Sue's own updates

checking-for-updates = Checking for updates
update-current-version = This is Sue { $version }.
sue-is-up-to-date = Sue is up to date
update-browser-is-newest = The browser always runs the newest Sue.
update-available = Sue { $version } is out
update-run-command = Sue updates through its package manager:
update-install-and-restart = Install and Restart
update-download-and-install = Download and Install
update-download = Download
update-copy-command = Copy Command
update-command-copied = Copied the command
update-release-page = Release Page
update-later = Later
update-downloading = Downloading Sue { $version }
update-progress = { $received } of { $total }
update-hide = Hide
update-cancel = Cancel Download
update-close = Close
update-quit-sue = Quit Sue
update-failed = Sue could not update
update-check-failed = Sue could not ask GitHub for the newest release: { $error }
update-download-failed = The download was not kept: { $error }
update-dmg-opened = The disk image is open: quit Sue, then drag the new Sue into Applications.
update-installer-opened = The system's installer takes it from here.
update-package-downloaded = Downloaded to { $path }. Install it with:
update-release-notes = Release Notes
update-notes-title = What is new in Sue { $version }
update-install = Install
update-try-again = Try Again
update-android-cancelled = The update was not installed. Tap Install to try again; if Android asks, let Sue install apps.
update-android-conflict = This copy of Sue was signed with an older key, so Android will not update it in place. Uninstall Sue once and install the new version; every update after that installs over it.

## keep.rs: saving the person's own things before an update

keep-title = Save your things first?
keep-why = A new version of Sue may not open what this one made. Save a copy into a folder of yours before you update.
keep-things = Save My Things
keep-things-why = Puts a copy of what you made into a folder of yours.
keep-nothing = You have nothing of your own in Sue yet.
keep-count = { $group } ({ $count })
keep-documents = Documents
keep-downloads = Downloads
keep-other = Other Folder
keep-pick = Choose Folder...
keep-pick-title = Choose a folder for your things
keep-into = A new folder in { $path }
keep-folder = Saved from Sue { $version }
keep-save = Save
keep-save-and-update = Save and Update
keep-skip = Update Without Saving
keep-back = Back
keep-stop = Stop
keep-saving = Saving your things
keep-saved = Your things are saved
keep-partly = Saved, but not everything
keep-saved-in = Your things are in { $path }
keep-go-on = Update Now
keep-show = Show Folder
keep-failed = Sue could not save your things
keep-settings = Settings
keep-settings-back = Sue's own files as they were, only to look things up. A new version may not read them.
keep-settings-file = Sue settings.suerice

# Saving and keeping work on a background job (the transfers list).
unsaved-work-transfer = Unsaved work: { $title }
the-save-stopped = the save stopped before it was done

invalid-native-project = This file does not contain a Sue project. Check the file type or try a recovery copy.

image-drop-title = Download dropped image?
image-drop-question = The browser provided a link. Download the image from { $domain } without signing in?
image-drop-download = Download
image-drop-failed = Could not download this image. Try copying and pasting it or dropping a saved file.

project-open-preview = Finish or cancel the current preview before opening a project.
project-open-unsaved = Sue could not keep a recovery copy. Save the current work before opening a project.

project-save-conflict = The project changed, moved, or is in use. Choose Save As to keep your edits in a separate file.

shared-page = Page
shared-pick = Choose the Shared Folder
shared-putting-in = Pages for the shared folder
shared-busy = Wait until the current save is done, then try again.
shared-new-cut = New Cut
shared-gone = The shared folder is gone.
shared-cannot-begin = Could not share this folder. { $error }
shared-cannot-go-back = Could not open that version. { $error }
shared-cannot-put-in = Not every page was put into the folder. { $error }
shared-also-open = { $name } on { $computer } has { $page } open too.
shared-newer = { $name } saved a newer { $page }.
shared-open-newer = Open the New One
shared-saved-beside = { $name } saved { $page } while you had it open. Yours is now { $copy }, and both are kept.
shared-open-theirs = Open the Other One
shared-two-saves = Two people saved one page at the same time. What { $name } drew is now { $file }.
