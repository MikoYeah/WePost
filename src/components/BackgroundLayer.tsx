import type { CustomBackgroundConfig } from '../types';

interface BackgroundLayerProps {
  config?: CustomBackgroundConfig;
  active: boolean;
  dark: boolean;
}

export function BackgroundLayer({ config, active, dark }: BackgroundLayerProps) {
  if (!active || !config?.enabled || !config.imageDataUrl || !config.imageDataUrl.startsWith('data:image/')) {
    return null;
  }

  const fitStyle =
    config.fit === 'repeat'
      ? { backgroundSize: 'auto', backgroundRepeat: 'repeat' as const }
      : { backgroundSize: config.fit, backgroundRepeat: 'no-repeat' as const };

  return (
    <div
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 z-[5] overflow-hidden select-none"
      style={{
        mixBlendMode: dark ? 'screen' : 'multiply',
      }}
    >
      <div
        className="absolute inset-0 transition-opacity duration-200"
        style={{
          backgroundImage: `url("${config.imageDataUrl}")`,
          backgroundPosition: config.position || 'center',
          ...fitStyle,
          opacity: Math.min(0.6, Math.max(0.02, config.opacity)),
          filter: config.blur > 0 ? `blur(${config.blur}px)` : undefined,
          transform: config.blur > 0 ? 'scale(1.06)' : undefined,
        }}
      />
    </div>
  );
}
