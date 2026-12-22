package com.magigun.sue;

import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.ContentResolver;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.provider.DocumentsContract;
import android.provider.Settings;
import android.provider.OpenableColumns;
import android.webkit.MimeTypeMap;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;

/**
 * Sue's activity: Android's native activity, which runs Sue from
 * libsue_android.so, plus the system's own file pickers (the Storage
 * Access Framework). Sue calls these methods through JNI
 * (crates/sue-platform/src/android.rs); there are no native methods.
 * The picker answers later: Sue polls takePicked, and copies documents in
 * and out on its own worker threads with copyIn, copyOut, createIn and
 * listIn. It also opens web pages (openUrl), installs Sue's own
 * updates (installPackage) and reaches the clipboard (copyText,
 * pasteText).
 */
public class SueActivity extends NativeActivity {
    private static final int PICK = 0x5E1;
    private static final String INSTALLED = "com.magigun.sue.INSTALLED";

    /** The last picker's answer, until taken: null while it is open. */
    private String picked;
    private boolean documentPick;
    private String grantTarget;
    private int grantFlags;

    /**
     * Shows the system's picker: 0 a document to open, 1 where to save
     * fileName, 2 a folder. Extensions narrow what it offers.
     */
    public void showPicker(int kind, String[] extensions, String fileName) {
        final Intent intent;
        int grants = Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION;
        if (kind == 2) {
            intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
        } else if (kind == 1) {
            intent = new Intent(Intent.ACTION_CREATE_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            intent.setType(mimeType(fileName));
            intent.putExtra(Intent.EXTRA_TITLE, fileName);
        } else {
            intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
            intent.addCategory(Intent.CATEGORY_OPENABLE);
            String[] types = mimeTypes(extensions);
            intent.setType(types.length == 1 ? types[0] : "*/*");
            if (types.length > 1) {
                intent.putExtra(Intent.EXTRA_MIME_TYPES, types);
            }
        }
        if (kind != 2) {
            grants |= Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION;
        }
        intent.addFlags(grants);
        synchronized (this) {
            picked = null;
            documentPick = kind != 2;
            grantTarget = null;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    startActivityForResult(intent, PICK);
                } catch (Exception error) {
                    answer("!" + why(error));
                }
            }
        });
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (request != PICK) {
            super.onActivityResult(request, result, data);
            return;
        }
        Uri uri = result == RESULT_OK && data != null ? data.getData() : null;
        synchronized (this) {
            if (documentPick && uri != null
                    && (data.getFlags() & Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION) != 0) {
                grantTarget = uri.toString();
                grantFlags = data.getFlags()
                    & (Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            }
            picked = uri == null ? "" : uri.toString();
        }
    }

    private synchronized void answer(String text) {
        picked = text;
    }

    /**
     * The picker's answer, once: null while it is open, "" when it was
     * cancelled, "!" and why when it failed, else the chosen URI.
     */
    public synchronized String takePicked() {
        String text = picked;
        picked = null;
        return text;
    }

    /** The name a document or folder shows people. */
    public String displayName(String text) {
        Uri uri = Uri.parse(text);
        String name = lookupName(uri);
        // Persist only the project documents Sue can reopen, never a folder
        // or a one-time import. Keep only modes actually granted by Android.
        int granted = 0;
        synchronized (this) {
            if (text.equals(grantTarget)) {
                granted = grantFlags;
                grantTarget = null;
            }
        }
        if (granted != 0 && name.toLowerCase(Locale.ROOT).endsWith(".sue")) {
            try {
                getContentResolver().takePersistableUriPermission(uri, granted);
            } catch (RuntimeException ignored) {
                // The temporary grant still works until it expires.
            }
        }
        return name;
    }

    private String lookupName(Uri uri) {
        try {
            if (DocumentsContract.isTreeUri(uri) && !DocumentsContract.isDocumentUri(this, uri)) {
                uri = DocumentsContract.buildDocumentUriUsingTree(uri, DocumentsContract.getTreeDocumentId(uri));
            }
            Cursor cursor = getContentResolver().query(
                    uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null);
            if (cursor != null) {
                try {
                    if (cursor.moveToFirst() && cursor.getString(0) != null) {
                        return cursor.getString(0);
                    }
                } finally {
                    cursor.close();
                }
            }
        } catch (Exception error) {
            // The last part of the URI will do.
        }
        String last = uri.getLastPathSegment();
        if (last == null) {
            return "file";
        }
        int colon = last.lastIndexOf(':');
        int slash = last.lastIndexOf('/');
        return last.substring(Math.max(colon, slash) + 1);
    }

    /** Copies the document at uri into the file at path: null when done, else why not. */
    public String copyIn(String uri, String path) {
        try (InputStream in = getContentResolver().openInputStream(Uri.parse(uri));
                OutputStream out = new FileOutputStream(path)) {
            if (in == null) {
                return "the document cannot be read";
            }
            pump(in, out);
            return null;
        } catch (Exception error) {
            return why(error);
        }
    }

    /** Writes the file at path over the document at uri: null when done, else why not. */
    public String copyOut(String path, String uri) {
        ContentResolver resolver = getContentResolver();
        Uri document = Uri.parse(uri);
        // A missing source must never truncate the destination. Closing a
        // provider stream can report the first error, so wait for it too.
        try (InputStream in = new FileInputStream(path);
                OutputStream out = replacement(resolver, document)) {
            if (out == null) {
                return "the document cannot be written";
            }
            pump(in, out);
            return null;
        } catch (Exception error) {
            return why(error);
        }
    }

    private static OutputStream replacement(ContentResolver resolver, Uri document)
            throws java.io.FileNotFoundException {
        try {
            return resolver.openOutputStream(document, "wt");
        } catch (java.io.FileNotFoundException | IllegalArgumentException | UnsupportedOperationException error) {
            // Plain "w" need not truncate. It can leave old bytes on the end
            // of a shorter project and silently produce a corrupt document.
            return resolver.openOutputStream(document, "rwt");
        }
    }

    /** Makes a document called name in the chosen folder: its URI, or "!" and why not. */
    public String createIn(String tree, String name) {
        try {
            Uri root = Uri.parse(tree);
            Uri folder = DocumentsContract.buildDocumentUriUsingTree(root, DocumentsContract.getTreeDocumentId(root));
            Uri made = DocumentsContract.createDocument(getContentResolver(), folder, mimeType(name), name);
            return made == null ? "!the folder made no file" : made.toString();
        } catch (Exception error) {
            return "!" + why(error);
        }
    }

    /**
     * The documents right inside the chosen folder, folders left out: a
     * line each, its URI, a tab and its name; or "!" and why not.
     */
    public String listIn(String tree) {
        try {
            Uri root = Uri.parse(tree);
            Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(root, DocumentsContract.getTreeDocumentId(root));
            Cursor cursor = getContentResolver().query(children, new String[] {
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                DocumentsContract.Document.COLUMN_MIME_TYPE,
            }, null, null, null);
            if (cursor == null) {
                return "!the folder cannot be read";
            }
            StringBuilder list = new StringBuilder();
            try {
                while (cursor.moveToNext()) {
                    String name = cursor.getString(1);
                    if (name == null || DocumentsContract.Document.MIME_TYPE_DIR.equals(cursor.getString(2))) {
                        continue;
                    }
                    list.append(DocumentsContract.buildDocumentUriUsingTree(root, cursor.getString(0)))
                            .append('\t')
                            .append(name.replace('\n', ' '))
                            .append('\n');
                }
            } finally {
                cursor.close();
            }
            return list.toString();
        } catch (Exception error) {
            return "!" + why(error);
        }
    }

    private static void pump(InputStream in, OutputStream out) throws java.io.IOException {
        byte[] buffer = new byte[1 << 16];
        int read;
        while ((read = in.read(buffer)) != -1) {
            out.write(buffer, 0, read);
        }
        out.flush();
    }

    private static String why(Exception error) {
        String message = error.getMessage();
        return message == null || message.isEmpty() ? error.getClass().getSimpleName() : message;
    }

    /** The MIME type of a file name's extension, or any bytes. */
    private static String mimeType(String name) {
        int dot = name == null ? -1 : name.lastIndexOf('.');
        String type = dot < 0 ? null : MimeTypeMap.getSingleton()
                .getMimeTypeFromExtension(name.substring(dot + 1).toLowerCase(Locale.ROOT));
        return type == null ? "application/octet-stream" : type;
    }

    /**
     * The MIME types of the extensions, or every kind when one has none
     * Android knows (a .sue project), so that no file is hidden.
     */
    private static String[] mimeTypes(String[] extensions) {
        List<String> types = new ArrayList<String>();
        if (extensions != null) {
            for (String extension : extensions) {
                String type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.toLowerCase(Locale.ROOT));
                if (type == null) {
                    return new String[] {"*/*"};
                }
                if (!types.contains(type)) {
                    types.add(type);
                }
            }
        }
        return types.isEmpty() ? new String[] {"*/*"} : types.toArray(new String[0]);
    }

    /** Puts text on the system clipboard: null, or why it failed. */
    public String copyText(String text) {
        try {
            ClipboardManager clipboard =
                (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            clipboard.setPrimaryClip(ClipData.newPlainText("Sue", text));
            return null;
        } catch (Exception error) {
            return why(error);
        }
    }

    /** The text on the system clipboard, or null when there is none. */
    public String pasteText() {
        try {
            ClipboardManager clipboard =
                (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
            ClipData clip = clipboard.getPrimaryClip();
            if (clip == null || clip.getItemCount() == 0) {
                return null;
            }
            CharSequence text = clip.getItemAt(0).coerceToText(this);
            return text == null ? null : text.toString();
        } catch (Exception error) {
            return null;
        }
    }

    /** Opens a web page in the system's browser: null, or why it failed. */
    public String openUrl(String url) {
        try {
            Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(intent);
            return null;
        } catch (Exception error) {
            return why(error);
        }
    }

    /**
     * Hands a downloaded APK (Sue's update) to the package installer, which
     * asks the person first: null, or why it failed. The installer's answer
     * comes back to onNewIntent.
     */
    public String installPackage(String path) {
        // A trial has its own application id and signing key. A mainline
        // release cannot upgrade it. Never request installer access here.
        if ("com.magigun.sue.trial".equals(getPackageName())) {
            return "Sue Trial requires a separate trial package.";
        }
        // Android asks once whether Sue may install apps: until it may, the
        // person is taken to that switch, and the update installs as soon
        // as they come back with it on.
        if (Build.VERSION.SDK_INT >= 26 && !getPackageManager().canRequestPackageInstalls()) {
            synchronized (this) {
                waitingInstall = path;
                installAnswer = null;
            }
            try {
                Intent allow = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:" + getPackageName()));
                allow.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(allow);
                return null;
            } catch (Exception error) {
                return why(error);
            }
        }
        synchronized (this) {
            installAnswer = null;
        }
        try {
            PackageInstaller installer = getPackageManager().getPackageInstaller();
            PackageInstaller.SessionParams params =
                new PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            int id = installer.createSession(params);
            PackageInstaller.Session session = installer.openSession(id);
            try {
                File file = new File(path);
                InputStream in = new FileInputStream(file);
                OutputStream out = session.openWrite("sue.apk", 0, file.length());
                try {
                    byte[] buffer = new byte[64 * 1024];
                    for (int read; (read = in.read(buffer)) != -1; ) {
                        out.write(buffer, 0, read);
                    }
                    session.fsync(out);
                } finally {
                    in.close();
                    out.close();
                }
                Intent intent = new Intent(this, SueActivity.class).setAction(INSTALLED);
                int flags = PendingIntent.FLAG_UPDATE_CURRENT;
                if (Build.VERSION.SDK_INT >= 31) {
                    flags |= PendingIntent.FLAG_MUTABLE;
                }
                PendingIntent done = PendingIntent.getActivity(this, id, intent, flags);
                session.commit(done.getIntentSender());
            } finally {
                session.close();
            }
            return null;
        } catch (Exception error) {
            return why(error);
        }
    }

    /** An update waiting for the person to let Sue install apps. */
    private String waitingInstall;
    /**
     * The package installer's last answer, until taken: null while there
     * is none, "" when the person cancelled, "conflict" when the installed
     * Sue was signed with another key, else why it failed.
     */
    private String installAnswer;

    @Override
    protected void onResume() {
        super.onResume();
        String path;
        synchronized (this) {
            path = waitingInstall;
        }
        if (path == null || Build.VERSION.SDK_INT < 26) {
            return;
        }
        synchronized (this) {
            waitingInstall = null;
        }
        if (getPackageManager().canRequestPackageInstalls()) {
            String why = installPackage(path);
            if (why != null) {
                synchronized (this) {
                    installAnswer = why;
                }
            }
        } else {
            synchronized (this) {
                installAnswer = "";
            }
        }
    }

    /** The package installer's last answer, once (see installAnswer). */
    public synchronized String takeInstallAnswer() {
        String text = installAnswer;
        installAnswer = null;
        return text;
    }

    /** The package installer's answer: it may want the person to confirm. */
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        if (intent == null || !INSTALLED.equals(intent.getAction())) {
            return;
        }
        int status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE);
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT);
            if (confirm != null) {
                confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
                startActivity(confirm);
            }
            return;
        }
        if (status == PackageInstaller.STATUS_SUCCESS) {
            return;
        }
        String answer;
        if (status == PackageInstaller.STATUS_FAILURE_ABORTED) {
            answer = "";
        } else if (status == PackageInstaller.STATUS_FAILURE_CONFLICT
                || status == PackageInstaller.STATUS_FAILURE_INCOMPATIBLE) {
            answer = "conflict";
        } else {
            String message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
            answer = message == null || message.isEmpty() ? "status " + status : message;
        }
        synchronized (this) {
            installAnswer = answer;
        }
    }
}
