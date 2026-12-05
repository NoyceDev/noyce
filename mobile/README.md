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

## iOS

There is no native iOS app. The same console works in Safari as an installable web app (`web/public/manifest.webmanifest`, `web/public/sw.js`), with web push on iOS 16.4 and later when installed to the home screen.
