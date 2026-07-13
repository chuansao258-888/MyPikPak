'use strict'

// API compatibility metadata used by the unofficial Electron client. Runtime
// overrides make request-shape testing possible without editing tracked code.
// Never add user credentials, tokens, or live override values to this file.

function env(name, fallback) {
  const v = process.env[name]
  return v && v.length ? v : fallback
}

module.exports = {
  clientVersion: env('PIKPAK_CLIENT_VERSION', '0.0.1'),
  packageName: env('PIKPAK_PACKAGE_NAME', 'mypikpak.com'),
  // Desktop OAuth client metadata.
  oAuthClientId: env('PIKPAK_OAUTH_CLIENT_ID', 'YvtoWO6GNHiuCl7x'),
  oAuthRedirectUri: env('PIKPAK_OAUTH_REDIRECT_URI', 'https://local.mypikpak.com/auth'),
  // Shield/captcha timestamp is a fixed sentinel in the C++ client.
  shieldCaptchaTimestamp: env('PIKPAK_SHIELD_CAPTCHA_TIMESTAMP', '1781604467248'),
  // RFC 7636 §4.1 unreserved set, used for PKCE code_verifier generation.
  verifierAlphabet:
    'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~',
}
