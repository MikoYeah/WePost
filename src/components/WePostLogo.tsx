import type { LogoPreset } from '../types';

interface WePostLogoProps {
  preset?: LogoPreset;
  size?: number;
  className?: string;
}

export function WePostLogo({ preset = 'origami', size = 14, className = '' }: WePostLogoProps) {
  switch (preset) {
    case 'origami':
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.9"
          strokeLinecap="round"
          strokeLinejoin="round"
          className={className}
          aria-hidden="true"
        >
          <path d="M4 19L19 4" />
          <path d="M19 4L14 20L11 13L4 10L19 4Z" />
        </svg>
      );

    case 'bolt':
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 16 16"
          fill="none"
          className={className}
          aria-hidden="true"
        >
          <path
            d="M9.2 1.6L3.2 8.9H7.7L6.8 14.4L12.8 7.1H8.3L9.2 1.6Z"
            fill="currentColor"
          />
        </svg>
      );

    case 'compass':
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 16 16"
          fill="none"
          className={className}
          aria-hidden="true"
        >
          <path
            d="M8 1.4L9.7 6.3L14.6 8L9.7 9.7L8 14.6L6.3 9.7L1.4 8L6.3 6.3L8 1.4Z"
            fill="currentColor"
          />
          <circle cx="8" cy="8" r="1.4" fill="var(--surface-bg)" />
        </svg>
      );

    case 'prism':
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 16 16"
          fill="none"
          className={className}
          aria-hidden="true"
        >
          <path d="M2.2 3L8 13.8L13.8 3H10.6L8 8.3L5.4 3H2.2Z" fill="currentColor" />
          <path d="M6.4 3L8 6.1L9.6 3H6.4Z" fill="currentColor" fillOpacity="0.38" />
        </svg>
      );

    case 'terminal':
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 16 16"
          fill="none"
          className={className}
          aria-hidden="true"
        >
          <rect
            x="1.6"
            y="2.4"
            width="12.8"
            height="11.2"
            rx="2.6"
            stroke="currentColor"
            strokeWidth="1.4"
          />
          <path
            d="M4.6 6L6.8 8L4.6 10"
            stroke="currentColor"
            strokeWidth="1.45"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path
            d="M8.4 10H11.4"
            stroke="currentColor"
            strokeWidth="1.45"
            strokeLinecap="round"
          />
        </svg>
      );

    case 'sail':
    default:
      return (
        <svg
          width={size}
          height={size}
          viewBox="0 0 16 16"
          fill="none"
          className={className}
          aria-hidden="true"
        >
          <path d="M9.5 2L3.2 12.2H9.5V2Z" fill="currentColor" />
          <path d="M11 5.2L13.6 12.2H11V5.2Z" fill="currentColor" fillOpacity="0.42" />
          <path
            d="M2.5 13.7H13.8"
            stroke="currentColor"
            strokeWidth="1.2"
            strokeLinecap="round"
            strokeOpacity="0.65"
          />
        </svg>
      );
  }
}
