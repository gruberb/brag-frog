import type { ButtonHTMLAttributes } from 'react';
import { cn } from '@/lib/cn';
import { Spinner } from './Spinner';

/**
 * Semantic variants, one visual style per intent so the same action looks the same everywhere:
 * primary (add/submit), transfer (import/export/download), action (completes or activates something),
 * danger (delete/remove), toggle (switches a UI mode, shows its state), ghost (chrome such as close).
 */
type Props = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'default' | 'primary' | 'ghost' | 'danger' | 'transfer' | 'action' | 'toggle';
  size?: 'md' | 'sm';
  /** Decorative leading glyph, hidden from assistive tech so the accessible name stays the label. */
  icon?: string;
  pending?: boolean;
};

export function Button({ variant = 'default', size = 'md', icon, pending, disabled, className, type = 'button', children, ...rest }: Props) {
  return (
    <button
      type={type}
      className={cn('btn', variant !== 'default' && variant, size === 'sm' && 'sm', className)}
      {...rest}
      disabled={disabled || pending}
      aria-busy={pending || rest['aria-busy']}
    >
      {(pending || icon) && <span aria-hidden="true" className="button-icon">{pending ? <Spinner /> : icon}</span>}
      {children}
    </button>
  );
}
