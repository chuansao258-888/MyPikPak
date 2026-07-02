'use strict'

// Port of src/api/Secrets.h. These are reverse-engineered PikPak *app*
// credentials (already documented in docs/superpowers/plans/README.md), not
// user secrets. Values match Secrets.h exactly so the golden-vector tests
// reproduce the C++ request shapes.
//
// Any value can be overridden at runtime via a `PIKPAK_*` env var, mirroring
// the Qt client's Secrets.h runtime-override support (Qt keeps Secrets.h
// gitignored; here the file ships but stays overridable so you don't have to
// edit code to test a different client_id/secret against the live API).

function env(name, fallback) {
  const v = process.env[name]
  return v && v.length ? v : fallback
}

module.exports = {
  androidClientId: env('PIKPAK_ANDROID_CLIENT_ID', 'YNxGb9QS2hGV9uK1PjJRYgYGQ'),
  androidClientSecret: env('PIKPAK_ANDROID_CLIENT_SECRET', 'db302f1c1c5e451a80474c5ce3a34589'),
  clientVersion: env('PIKPAK_CLIENT_VERSION', '0.0.1'),
  packageName: env('PIKPAK_PACKAGE_NAME', 'mypikpak.com'),
  // Desktop OAuth client (declared publicly in PikPakClient.h).
  oAuthClientId: env('PIKPAK_OAUTH_CLIENT_ID', 'YvtoWO6GNHiuCl7x'),
  oAuthRedirectUri: env('PIKPAK_OAUTH_REDIRECT_URI', 'https://local.mypikpak.com/auth'),
  oAuthProviderId: env('PIKPAK_OAUTH_PROVIDER_ID', 'google.com'),
  // Shield/captcha timestamp is a fixed sentinel in the C++ client.
  shieldCaptchaTimestamp: env('PIKPAK_SHIELD_CAPTCHA_TIMESTAMP', '1781604467248'),
  // RFC 7636 §4.1 unreserved set, used for PKCE code_verifier generation.
  verifierAlphabet:
    'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~',
}
