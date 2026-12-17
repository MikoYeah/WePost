import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  Check,
  Copy,
  Eye,
  EyeOff,
  KeyRound,
  Link2,
  Loader2,
  ShieldCheck,
  Trash2,
} from 'lucide-react';
import type {
  ApiResponse,
  AuthConfig,
  AuthType,
  AwsSigV4Config,
  EnvConfig,
  OAuth2Config,
  OAuth2GrantType,
} from '../types';
import {
  buildOAuth2AuthorizeUrl,
  buildOAuth2TokenBody,
  generatePkcePair,
} from '../utils/authEngine';
import { resolveTemplate } from '../utils/format';
import { useI18n } from '../utils/i18n';
import { FriendlyErrorBanner } from './FriendlyErrorBanner';

interface AuthPanelProps {
  auth: AuthConfig;
  activeEnv: EnvConfig;
  allowInherit?: boolean;
  inheritedFrom?: string;
  inheritedAuth?: AuthConfig;
  onChange: (next: AuthConfig) => void;
  onNotify?: (msg: string) => void;
}

const DEFAULT_OAUTH2: OAuth2Config = {
  grantType: 'client_credentials',
  authUrl: '',
  tokenUrl: '',
  clientId: '',
  clientSecret: '',
  username: '',
  password: '',
  redirectUri: 'http://localhost:8080/callback',
  scope: '',
  usePkce: true,
  headerPrefix: 'Bearer',
  accessToken: '',
};

const DEFAULT_AWS: AwsSigV4Config = {
  accessKeyId: '',
  secretAccessKey: '',
  sessionToken: '',
  region: 'us-east-1',
  service: 'execute-api',
};

export function AuthPanel({
  auth,
  activeEnv,
  allowInherit = false,
  inheritedFrom,
  inheritedAuth,
  onChange,
  onNotify,
}: AuthPanelProps) {
  const { t } = useI18n();
  const [showSecret, setShowSecret] = useState(false);
  const [fetchingToken, setFetchingToken] = useState(false);
  const [oauthError, setOauthError] = useState<string | null>(null);
  const [pkceVerifier, setPkceVerifier] = useState<string>('');
  const [authCodeInput, setAuthCodeInput] = useState('');
  const [copiedAuthUrl, setCopiedAuthUrl] = useState(false);

  const updateAuth = (patch: Partial<AuthConfig>) => {
    onChange({ ...auth, ...patch });
  };

  const oauth2: OAuth2Config = { ...DEFAULT_OAUTH2, ...(auth.oauth2 || {}) };
  const awsv4: AwsSigV4Config = { ...DEFAULT_AWS, ...(auth.awsv4 || {}) };

  const updateOAuth2 = (patch: Partial<OAuth2Config>) => {
    updateAuth({ oauth2: { ...oauth2, ...patch } });
  };

  const updateAws = (patch: Partial<AwsSigV4Config>) => {
    updateAuth({ awsv4: { ...awsv4, ...patch } });
  };

  const authTypes: { id: AuthType; label: string }[] = [
    ...(allowInherit ? [{ id: 'inherit' as const, label: t('authInherit') }] : []),
    { id: 'none', label: t('authNone') },
    { id: 'bearer', label: t('authBearer') },
    { id: 'basic', label: t('authBasic') },
    { id: 'digest', label: 'Digest' },
    { id: 'apikey', label: t('authApiKey') },
    { id: 'oauth2', label: t('authOAuth2') },
    { id: 'awsv4', label: t('authAwsV4') },
  ];

  const handleCopyAuthUrl = async () => {
    setOauthError(null);
    try {
      let challenge: string | undefined;
      if (oauth2.usePkce !== false) {
        const pair = await generatePkcePair();
        setPkceVerifier(pair.verifier);
        challenge = pair.challenge;
      }
      const url = buildOAuth2AuthorizeUrl(oauth2, activeEnv, challenge);
      if (!url) {
        setOauthError('Authorization URL is required');
        return;
      }
      await navigator.clipboard.writeText(url);
      setCopiedAuthUrl(true);
      onNotify?.('Copied OAuth 2.0 Authorization URL');
      setTimeout(() => setCopiedAuthUrl(false), 1600);
    } catch (e) {
      setOauthError(String(e));
    }
  };

  const handleFetchOAuthToken = async (exchangeCode?: string) => {
    setOauthError(null);
    const { tokenUrl, body, headers } = buildOAuth2TokenBody(oauth2, activeEnv, {
      code: exchangeCode,
      codeVerifier: pkceVerifier || undefined,
    });
    if (!tokenUrl) {
      setOauthError('Token URL is required');
      return;
    }
    setFetchingToken(true);
    try {
      const res = await invoke<ApiResponse>('send_http_request', {
        payload: {
          method: 'POST',
          url: tokenUrl,
          headers,
          body,
          timeoutMs: 20000,
          proxyMode: 'auto',
          verifySsl: false,
          followRedirects: true,
        },
      });
      if (res.status >= 400) {
        setOauthError(`HTTP ${res.status}: ${res.body.slice(0, 260)}`);
        return;
      }
      const json = JSON.parse(res.body) as {
        access_token?: string;
        refresh_token?: string;
        expires_in?: number;
        error?: string;
        error_description?: string;
      };
      if (!json.access_token) {
        setOauthError(json.error_description || json.error || 'No access_token in response');
        return;
      }
      updateOAuth2({
        accessToken: json.access_token,
        refreshToken: json.refresh_token || oauth2.refreshToken,
        expiresAt: json.expires_in ? Date.now() + json.expires_in * 1000 : undefined,
      });
      setAuthCodeInput('');
      onNotify?.('OAuth 2.0 Access Token updated');
    } catch (e) {
      setOauthError(String(e));
    } finally {
      setFetchingToken(false);
    }
  };

  return (
    <div className="space-y-4">
      <div
        className="inline-flex flex-wrap p-0.5 rounded-[6px] gap-0.5"
        style={{ backgroundColor: 'var(--surface-subtle)' }}
      >
        {authTypes.map((opt) => {
          const selected = auth.type === opt.id;
          return (
            <button
              key={opt.id}
              type="button"
              onClick={() => updateAuth({ type: opt.id })}
              className={`h-7 px-2.5 rounded-[4px] text-xs transition-all cursor-pointer whitespace-nowrap ${
                selected
                  ? 'text-[var(--text-primary)] font-medium shadow-xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
              }`}
              style={{
                backgroundColor: selected ? 'var(--surface-bg)' : undefined,
              }}
            >
              {opt.label}
            </button>
          );
        })}
      </div>

      {auth.type === 'inherit' && (
        <div
          className="p-3.5 rounded-[6px] border flex items-start gap-2.5 text-xs"
          style={{
            borderColor: 'var(--border-hairline)',
            backgroundColor: 'var(--surface-subtle)',
          }}
        >
          <ShieldCheck size={16} className="shrink-0 mt-0.5 text-emerald-500" />
          <div className="space-y-0.5 text-[var(--text-secondary)]">
            {inheritedFrom && inheritedAuth && inheritedAuth.type !== 'none' ? (
              <div className="font-medium text-[var(--text-primary)]">
                {t('authInheritActive', {
                  source: inheritedFrom,
                  type: inheritedAuth.type.toUpperCase(),
                })}
              </div>
            ) : (
              <div>{t('authInheritNone')}</div>
            )}
          </div>
        </div>
      )}

      {auth.type === 'none' && (
        <div className="py-6 flex flex-col items-center justify-center gap-2 text-center text-xs text-[var(--text-muted)]">
          <ShieldCheck size={20} className="opacity-40" />
          <span>{t('authNoneDesc')}</span>
          <span className="text-[11px] opacity-80">{t('authNoneSub')}</span>
        </div>
      )}

      {auth.type === 'bearer' && (
        <div className="space-y-3 max-w-lg">
          <label className="block space-y-1.5">
            <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
              {t('bearerToken')}
            </span>
            <div className="relative flex items-center">
              <input
                type={showSecret ? 'text' : 'password'}
                value={auth.token || ''}
                onChange={(e) => updateAuth({ token: e.target.value })}
                placeholder="{{token}} or eyJhbGciOi..."
                spellCheck={false}
                className="w-full h-8 pl-2.5 pr-9 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
              <button
                type="button"
                onClick={() => setShowSecret((s) => !s)}
                className="absolute right-2.5 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                {showSecret ? <EyeOff size={13.5} /> : <Eye size={13.5} />}
              </button>
            </div>
          </label>
          {auth.token?.trim() && (
            <div className="text-[11px] font-mono-code text-[var(--text-muted)] truncate">
              Header → Authorization: Bearer{' '}
              {showSecret ? resolveTemplate(auth.token, activeEnv) : '••••••••'}
            </div>
          )}
        </div>
      )}

      {(auth.type === 'basic' || auth.type === 'digest') && (
        <div className="space-y-3 max-w-lg">
          <label className="block space-y-1.5">
            <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
              {t('username')}
            </span>
            <input
              value={auth.username || ''}
              onChange={(e) => updateAuth({ username: e.target.value })}
              placeholder="username or {{user}}"
              spellCheck={false}
              className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
              style={{
                backgroundColor: 'var(--surface-subtle)',
                border: '1px solid var(--border-subtle)',
              }}
            />
          </label>
          <label className="block space-y-1.5">
            <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
              {t('password')}
            </span>
            <div className="relative flex items-center">
              <input
                type={showSecret ? 'text' : 'password'}
                value={auth.password || ''}
                onChange={(e) => updateAuth({ password: e.target.value })}
                placeholder="password or {{pass}}"
                spellCheck={false}
                className="w-full h-8 pl-2.5 pr-9 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
              <button
                type="button"
                onClick={() => setShowSecret((s) => !s)}
                className="absolute right-2.5 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                {showSecret ? <EyeOff size={13.5} /> : <Eye size={13.5} />}
              </button>
            </div>
          </label>
          {auth.type === 'digest' && (
            <div className="text-[11px] text-[var(--text-muted)]">
              RFC 7616 / 2617: Automatically handles 401 WWW-Authenticate MD5 / SHA-256 challenge-response.
            </div>
          )}
        </div>
      )}

      {auth.type === 'apikey' && (
        <div className="space-y-3 max-w-lg">
          <div className="grid grid-cols-2 gap-3">
            <label className="block space-y-1.5">
              <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                {t('keyName')}
              </span>
              <input
                value={auth.apiKeyName ?? 'X-API-Key'}
                onChange={(e) => updateAuth({ apiKeyName: e.target.value })}
                placeholder="X-API-Key"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
            <label className="block space-y-1.5">
              <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
                {t('addTo')}
              </span>
              <div
                className="h-8 p-0.5 rounded-[6px] grid grid-cols-2"
                style={{ backgroundColor: 'var(--surface-subtle)' }}
              >
                {(['header', 'query'] as const).map((loc) => {
                  const sel = (auth.apiKeyIn || 'header') === loc;
                  return (
                    <button
                      key={loc}
                      type="button"
                      onClick={() => updateAuth({ apiKeyIn: loc })}
                      className={`rounded-[4px] text-xs capitalize transition-all cursor-pointer ${
                        sel
                          ? 'text-[var(--text-primary)] font-medium shadow-xs'
                          : 'text-[var(--text-muted)]'
                      }`}
                      style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                    >
                      {loc === 'header' ? 'Header' : 'Query'}
                    </button>
                  );
                })}
              </div>
            </label>
          </div>

          <label className="block space-y-1.5">
            <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
              {t('value')}
            </span>
            <div className="relative flex items-center">
              <input
                type={showSecret ? 'text' : 'password'}
                value={auth.apiKeyValue || ''}
                onChange={(e) => updateAuth({ apiKeyValue: e.target.value })}
                placeholder="{{apiKey}}"
                spellCheck={false}
                className="w-full h-8 pl-2.5 pr-9 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)] placeholder:text-[var(--text-muted)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
              <button
                type="button"
                onClick={() => setShowSecret((s) => !s)}
                className="absolute right-2.5 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                {showSecret ? <EyeOff size={13.5} /> : <Eye size={13.5} />}
              </button>
            </div>
          </label>
        </div>
      )}

      {auth.type === 'oauth2' && (
        <div className="space-y-3 max-w-xl">
          {/* Grant Type Selector */}
          <div className="space-y-1.5">
            <span className="text-[11.5px] font-medium text-[var(--text-secondary)]">
              {t('oauthGrantType')}
            </span>
            <div
              className="inline-flex flex-wrap p-0.5 rounded-[6px] gap-0.5"
              style={{ backgroundColor: 'var(--surface-subtle)' }}
            >
              {(
                [
                  { id: 'client_credentials', label: t('oauthClientCreds') },
                  { id: 'password', label: t('oauthPassword') },
                  { id: 'authorization_code', label: t('oauthAuthCode') },
                ] as { id: OAuth2GrantType; label: string }[]
              ).map((g) => {
                const sel = oauth2.grantType === g.id;
                return (
                  <button
                    key={g.id}
                    type="button"
                    onClick={() => updateOAuth2({ grantType: g.id })}
                    className={`h-6 px-2.5 rounded-[4px] text-[11.5px] transition-all cursor-pointer ${
                      sel
                        ? 'text-[var(--text-primary)] font-medium shadow-xs'
                        : 'text-[var(--text-muted)] hover:text-[var(--text-secondary)]'
                    }`}
                    style={{ backgroundColor: sel ? 'var(--surface-bg)' : undefined }}
                  >
                    {g.label}
                  </button>
                );
              })}
            </div>
          </div>

          {oauth2.grantType === 'authorization_code' && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <label className="block space-y-1">
                <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                  {t('oauthAuthUrl')}
                </span>
                <input
                  value={oauth2.authUrl || ''}
                  onChange={(e) => updateOAuth2({ authUrl: e.target.value })}
                  placeholder="https://auth.example.com/authorize"
                  spellCheck={false}
                  className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-subtle)',
                  }}
                />
              </label>
              <label className="block space-y-1">
                <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                  {t('oauthRedirectUri')}
                </span>
                <input
                  value={oauth2.redirectUri || ''}
                  onChange={(e) => updateOAuth2({ redirectUri: e.target.value })}
                  placeholder="http://localhost:8080/callback"
                  spellCheck={false}
                  className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-subtle)',
                  }}
                />
              </label>
            </div>
          )}

          <label className="block space-y-1">
            <span className="text-[11px] font-medium text-[var(--text-secondary)]">
              {t('oauthTokenUrl')}
            </span>
            <input
              value={oauth2.tokenUrl}
              onChange={(e) => updateOAuth2({ tokenUrl: e.target.value })}
              placeholder="https://auth.example.com/oauth/token"
              spellCheck={false}
              className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
              style={{
                backgroundColor: 'var(--surface-subtle)',
                border: '1px solid var(--border-subtle)',
              }}
            />
          </label>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('oauthClientId')}
              </span>
              <input
                value={oauth2.clientId}
                onChange={(e) => updateOAuth2({ clientId: e.target.value })}
                placeholder="{{clientId}}"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('oauthClientSecret')}
              </span>
              <input
                type={showSecret ? 'text' : 'password'}
                value={oauth2.clientSecret || ''}
                onChange={(e) => updateOAuth2({ clientSecret: e.target.value })}
                placeholder="{{clientSecret}}"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
          </div>

          {oauth2.grantType === 'password' && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <label className="block space-y-1">
                <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                  {t('username')}
                </span>
                <input
                  value={oauth2.username || ''}
                  onChange={(e) => updateOAuth2({ username: e.target.value })}
                  spellCheck={false}
                  className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-subtle)',
                  }}
                />
              </label>
              <label className="block space-y-1">
                <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                  {t('password')}
                </span>
                <input
                  type={showSecret ? 'text' : 'password'}
                  value={oauth2.password || ''}
                  onChange={(e) => updateOAuth2({ password: e.target.value })}
                  spellCheck={false}
                  className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-subtle)',
                  }}
                />
              </label>
            </div>
          )}

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('oauthScope')}
              </span>
              <input
                value={oauth2.scope || ''}
                onChange={(e) => updateOAuth2({ scope: e.target.value })}
                placeholder="read write"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('oauthHeaderPrefix')}
              </span>
              <input
                value={oauth2.headerPrefix ?? 'Bearer'}
                onChange={(e) => updateOAuth2({ headerPrefix: e.target.value })}
                placeholder="Bearer"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
          </div>

          {/* Token Acquisition Controls */}
          {oauth2.grantType === 'authorization_code' ? (
            <div className="space-y-2 pt-0.5">
              <div className="flex items-center gap-2 flex-wrap">
                <button
                  type="button"
                  onClick={() => void handleCopyAuthUrl()}
                  className="h-7 px-3 rounded-[6px] border flex items-center gap-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--surface-hover)] transition-colors cursor-pointer"
                  style={{
                    borderColor: 'var(--border-subtle)',
                    backgroundColor: 'var(--surface-bg)',
                  }}
                >
                  {copiedAuthUrl ? <Check size={12} className="text-emerald-500" /> : <Link2 size={12} />}
                  <span>{t('oauthOpenAuthUrl')}</span>
                </button>
              </div>
              <div className="flex items-center gap-2">
                <input
                  value={authCodeInput}
                  onChange={(e) => setAuthCodeInput(e.target.value)}
                  placeholder={t('oauthAuthCodePlaceholder')}
                  spellCheck={false}
                  className="flex-1 h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-subtle)',
                  }}
                />
                <button
                  type="button"
                  disabled={fetchingToken || !authCodeInput.trim()}
                  onClick={() => void handleFetchOAuthToken(authCodeInput)}
                  className="h-8 px-3 rounded-[6px] flex items-center gap-1.5 text-xs font-medium disabled:opacity-45 cursor-pointer shrink-0"
                  style={{
                    backgroundColor: 'var(--accent-solid)',
                    color: 'var(--accent-solid-fg)',
                  }}
                >
                  {fetchingToken ? <Loader2 size={12} className="animate-spin" /> : <KeyRound size={12} />}
                  <span>{t('oauthExchangeCode')}</span>
                </button>
              </div>
            </div>
          ) : (
            <div className="flex items-center gap-2 pt-0.5">
              <button
                type="button"
                disabled={fetchingToken}
                onClick={() => void handleFetchOAuthToken()}
                className="h-8 px-3.5 rounded-[6px] flex items-center gap-1.5 text-xs font-medium disabled:opacity-50 cursor-pointer"
                style={{
                  backgroundColor: 'var(--accent-solid)',
                  color: 'var(--accent-solid-fg)',
                }}
              >
                {fetchingToken ? <Loader2 size={12} className="animate-spin" /> : <KeyRound size={12} />}
                <span>{fetchingToken ? t('oauthFetching') : t('oauthFetchToken')}</span>
              </button>
            </div>
          )}

          {oauthError && <FriendlyErrorBanner error={oauthError} context="oauth" />}

          {/* Active Access Token Card */}
          <div
            className="rounded-[6px] border p-2.5 space-y-1.5"
            style={{
              borderColor: 'var(--border-hairline)',
              backgroundColor: 'var(--shell-bg)',
            }}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('oauthCurrentToken')}
              </span>
              {oauth2.accessToken && (
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => {
                      navigator.clipboard.writeText(oauth2.accessToken || '').catch(() => {});
                      onNotify?.(t('copied'));
                    }}
                    className="h-5 px-1.5 rounded text-[10.5px] text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--surface-hover)] flex items-center gap-1 cursor-pointer"
                  >
                    <Copy size={10.5} />
                    <span>{t('copy')}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => updateOAuth2({ accessToken: '', expiresAt: undefined })}
                    className="h-5 px-1.5 rounded text-[10.5px] text-[var(--text-muted)] hover:text-rose-500 hover:bg-[var(--surface-hover)] flex items-center gap-1 cursor-pointer"
                  >
                    <Trash2 size={10.5} />
                    <span>{t('oauthClearToken')}</span>
                  </button>
                </div>
              )}
            </div>
            <input
              type={showSecret ? 'text' : 'password'}
              value={oauth2.accessToken || ''}
              onChange={(e) => updateOAuth2({ accessToken: e.target.value })}
              placeholder="Paste or fetch access_token..."
              spellCheck={false}
              className="w-full h-7 px-2 rounded-[5px] font-mono-code text-[11.5px] outline-none text-[var(--text-primary)]"
              style={{
                backgroundColor: 'var(--surface-bg)',
                border: '1px solid var(--border-subtle)',
              }}
            />
          </div>
        </div>
      )}

      {auth.type === 'awsv4' && (
        <div className="space-y-3 max-w-xl">
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('awsAccessKey')}
              </span>
              <input
                value={awsv4.accessKeyId}
                onChange={(e) => updateAws({ accessKeyId: e.target.value })}
                placeholder="AKIA... or {{awsKey}}"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('awsSecretKey')}
              </span>
              <div className="relative flex items-center">
                <input
                  type={showSecret ? 'text' : 'password'}
                  value={awsv4.secretAccessKey}
                  onChange={(e) => updateAws({ secretAccessKey: e.target.value })}
                  placeholder="{{awsSecret}}"
                  spellCheck={false}
                  className="w-full h-8 pl-2.5 pr-9 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                  style={{
                    backgroundColor: 'var(--surface-subtle)',
                    border: '1px solid var(--border-subtle)',
                  }}
                />
                <button
                  type="button"
                  onClick={() => setShowSecret((s) => !s)}
                  className="absolute right-2.5 text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                >
                  {showSecret ? <EyeOff size={13.5} /> : <Eye size={13.5} />}
                </button>
              </div>
            </label>
          </div>

          <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('awsRegion')}
              </span>
              <input
                value={awsv4.region}
                onChange={(e) => updateAws({ region: e.target.value })}
                placeholder="us-east-1"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
            <label className="block space-y-1">
              <span className="text-[11px] font-medium text-[var(--text-secondary)]">
                {t('awsService')}
              </span>
              <input
                value={awsv4.service}
                onChange={(e) => updateAws({ service: e.target.value })}
                placeholder="execute-api / s3 / sts"
                spellCheck={false}
                className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
                style={{
                  backgroundColor: 'var(--surface-subtle)',
                  border: '1px solid var(--border-subtle)',
                }}
              />
            </label>
          </div>

          <label className="block space-y-1">
            <span className="text-[11px] font-medium text-[var(--text-secondary)]">
              {t('awsSessionToken')}
            </span>
            <input
              type={showSecret ? 'text' : 'password'}
              value={awsv4.sessionToken || ''}
              onChange={(e) => updateAws({ sessionToken: e.target.value })}
              placeholder="Optional STS session token"
              spellCheck={false}
              className="w-full h-8 px-2.5 rounded-[6px] font-mono-code text-xs outline-none text-[var(--text-primary)]"
              style={{
                backgroundColor: 'var(--surface-subtle)',
                border: '1px solid var(--border-subtle)',
              }}
            />
          </label>

          <div className="text-[11px] text-[var(--text-muted)]">{t('awsAutoSignHint')}</div>
        </div>
      )}
    </div>
  );
}
