# Gnomcode Mobile Companion (Android & iOS)

The mobile companion wraps the shared Gnomcode Remote console (`web/app-ui/`) in Capacitor so Android, iOS, and PWA users share identical chat, approvals, files/diffs, and multi-host switching.

## Android (`mobile/android`)

- Build APK: `npm --prefix mobile run build:apk` (requires JDK 17+ and Android SDK).
- Sync web config: `npm --prefix mobile run sync`.
- Push: Firebase Cloud Messaging (`@capacitor/push-notifications`), token registered via `POST /api/push/subscription`.
- Revocation: Disable in Settings -> Notifications or revoke the device in desktop Settings -> Devices and phone.

## iOS Packaging & Store Distribution Plan

1. **Capacitor iOS target**: Add `@capacitor/ios` matching `@capacitor/core` (`8.5.3`), run `npx cap add ios`, and configure `NSUserNotification` + APNs capability in Xcode.
2. **Deep-linking & Universal Links**: Configure Associated Domains (`applinks:gnomcode.vercel.app`) so push notifications and `/console#/chat/<id>` open directly inside the app.
3. **Push delivery**: Register APNs device token or Web Push (iOS 16.4+ standalone PWA via `web.push.apple.com` already allowlisted in `web/lib/push-policy.ts`).
4. **Signing & Store Release**: Apple Developer Program signing certificate, App Store Connect provisioning profile, TestFlight internal/external beta track, and App Review privacy nutrition label (E2EE metadata only, zero telemetry).
