# Noyce Android app

The Android app is a Capacitor shell around the hosted Noyce console (`https://noyce.dev/console`, built from `web/app-ui`), so web changes reach the app after a website deploy without a new APK. It adds push notifications and home screen widgets (Activity, Limits, Today and Waiting) that read the desktop summary the signed-in desktop publishes. It controls a desktop through end-to-end encrypted Remote; it does not run agents itself.

## Build

Requires JDK 21, the Android SDK (platform 36) and a signing properties file kept outside the repo.

```sh
cd mobile && npm ci
# JAVA_HOME, ANDROID_HOME and NOYCE_ANDROID_SIGNING (storeFile, storePassword, keyAlias, keyPassword) must be set.
# NOYCE_GOOGLE_SERVICES (optional) points at google-services.json for Firebase push; never commit it.
npm run build:apk            # signed release: mobile/dist/noyce-android-<version>.apk
node scripts/build-apk.mjs --debug   # debug build for local testing
npm run sync                 # cap sync android, after changing capacitor.config.json
```

`versionName` follows `mobile/package.json`, which the release bumper keeps in step with the workspace version; `versionCode` is `major*10000+minor*100+patch`. The release runbook is `.agents/skills/cut-release/SKILL.md`.

## Push and revocation

Push uses Firebase Cloud Messaging (`@capacitor/push-notifications`); the device token is registered with `POST /api/push/subscription` on the site. Turn notifications off in Settings > Notifications, or revoke the device in the desktop's Settings > Devices and phone.

## Returning from the background

Android can suspend a WebView or close its sockets while the app is backgrounded, locked, or showing a file picker. Remote keeps a link that still works and rebuilds one that does not, about a second after the phone is unlocked. While the app is still in memory, a push also makes it fetch what is new, its own chat first, for up to 12 seconds. The message itself comes sealed with the push: `KeptPushes` holds it as it came until the page puts it into the saved chats.

Stay connected (Settings > Notifications, off by default) is a foreground service of the type `remoteMessaging` with a silent notification: While agents work, or Always. From Android 16 it asks to be shown as a live update. Without it there is no persistent background WebSocket. Push remains subject to notification settings and Android power restrictions.

In the same running page, the composer keeps the draft and selected files across reconnects. An upload waits up to 30 seconds for the connection, with progress text and Cancel. Failed sends restore the text and files; retry after reconnecting. Acknowledged uploads are reused when retrying those files, keeping the message stable for send-receipt deduplication. Requests already sent are not automatically replayed. If Android destroys the page, selected File objects cannot be restored: choose the files again.

On compact screens, Thinking effort and secondary actions move into More actions, and the focused editor has a bounded height. Limits bars represent used quota; reset times remain separate from estimated run-out times.

An agent startup choice, including a context recovery choice, still requires a response in its terminal. A completed answer alone does not prove an outstanding approval is stale. The reported Claude waiting case in #785 needs the live host setup response and terminal screen before changing prompt classification.

## Going back

The back gesture and button are given to the page first (`web/app-ui`): they close what is open, then go from a chat to the chat list. When nothing is left to close the app goes to the background and keeps its state.

## iOS

There is no native iOS app. The same console works in Safari as an installable web app (`web/public/manifest.webmanifest`, `web/public/sw.js`), with web push on iOS 16.4 and later when installed to the home screen.
