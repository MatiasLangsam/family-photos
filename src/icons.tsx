// Small line icons, drawn here so the app needs no icon downloads.
import type { ReactNode } from "react";

type Props = { size?: number; filled?: boolean };

function Svg({ size = 20, children, filled }: Props & { children: ReactNode }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill={filled ? "currentColor" : "none"}
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {children}
    </svg>
  );
}

export const Icon = {
  Photos: (p: Props) => <Svg {...p}><rect x="3" y="4" width="18" height="16" rx="2.5" /><circle cx="8.5" cy="9.5" r="1.6" /><path d="M21 16l-5-5-8 8" /></Svg>,
  Heart: (p: Props) => <Svg {...p}><path d="M12 20.5s-7.5-4.4-7.5-10A4.3 4.3 0 0 1 12 8a4.3 4.3 0 0 1 7.5 2.5c0 5.6-7.5 10-7.5 10z" /></Svg>,
  Album: (p: Props) => <Svg {...p}><rect x="3" y="6.5" width="14" height="13" rx="2" /><path d="M7 3.5h12a2 2 0 0 1 2 2v11" /></Svg>,
  Archive: (p: Props) => <Svg {...p}><rect x="3" y="4" width="18" height="4.5" rx="1" /><path d="M5 8.5v10a1.5 1.5 0 0 0 1.5 1.5h11a1.5 1.5 0 0 0 1.5-1.5v-10M10 13h4" /></Svg>,
  Unarchive: (p: Props) => <Svg {...p}><rect x="3" y="4" width="18" height="4.5" rx="1" /><path d="M5 8.5v10a1.5 1.5 0 0 0 1.5 1.5h11a1.5 1.5 0 0 0 1.5-1.5v-10M12 17v-5M9.5 14l2.5-2.5 2.5 2.5" /></Svg>,
  Trash: (p: Props) => <Svg {...p}><path d="M4 7h16M9.5 7V4.5h5V7M6.5 7l.8 12a1.5 1.5 0 0 0 1.5 1.4h6.4a1.5 1.5 0 0 0 1.5-1.4l.8-12M10 11v5.5M14 11v5.5" /></Svg>,
  Restore: (p: Props) => <Svg {...p}><path d="M4 12a8 8 0 1 0 2.6-5.9M4 4.5v4h4" /><path d="M12 8v4.5l3 1.8" /></Svg>,
  Import: (p: Props) => <Svg {...p}><path d="M12 3.5v11M7.5 10.5l4.5 4.5 4.5-4.5M4.5 17v2a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5v-2" /></Svg>,
  Folder: (p: Props) => <Svg {...p}><path d="M3.5 7a2 2 0 0 1 2-2h4l2 2.5h7a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" /></Svg>,
  Close: (p: Props) => <Svg {...p}><path d="M6 6l12 12M18 6L6 18" /></Svg>,
  Back: (p: Props) => <Svg {...p}><path d="M19 12H5M11 6l-6 6 6 6" /></Svg>,
  Prev: (p: Props) => <Svg {...p}><path d="M15 5l-7 7 7 7" /></Svg>,
  Next: (p: Props) => <Svg {...p}><path d="M9 5l7 7-7 7" /></Svg>,
  Info: (p: Props) => <Svg {...p}><circle cx="12" cy="12" r="8.5" /><path d="M12 11v5.5M12 7.6v.1" /></Svg>,
  Play: (p: Props) => <Svg {...p} filled><path d="M8 5.5v13l10.5-6.5z" /></Svg>,
  Pause: (p: Props) => <Svg {...p} filled><rect x="6.5" y="5.5" width="3.8" height="13" rx="1" /><rect x="13.7" y="5.5" width="3.8" height="13" rx="1" /></Svg>,
  Slideshow: (p: Props) => <Svg {...p}><rect x="3" y="4.5" width="18" height="12.5" rx="2" /><path d="M10.2 8.5v4.5l4-2.250zM8 20.5h8" /></Svg>,
  Check: (p: Props) => <Svg {...p}><path d="M5 12.5l4.5 4.5L19 7.5" /></Svg>,
  Plus: (p: Props) => <Svg {...p}><path d="M12 5v14M5 12h14" /></Svg>,
  Film: (p: Props) => <Svg {...p}><rect x="3.5" y="4" width="17" height="16" rx="2" /><path d="M8 4v16M16 4v16M3.5 9.3H8M3.5 14.7H8M16 9.3h4.5M16 14.7h4.5" /></Svg>,
  NoPreview: (p: Props) => <Svg {...p}><rect x="3" y="4" width="18" height="16" rx="2.5" /><path d="M4 4l16 16" /></Svg>,
  Shuffle: (p: Props) => <Svg {...p}><path d="M3.5 7h3.2c5 0 5.6 10 10.6 10H20M3.5 17h3.2c1.6 0 2.7-1 3.6-2.4M20 7h-2.7c-1.6 0-2.7 1-3.6 2.4M17.5 4.5L20 7l-2.5 2.5M17.5 14.5L20 17l-2.5 2.5" /></Svg>,
  Open: (p: Props) => <Svg {...p}><path d="M13.5 4.5h6v6M19.5 4.5l-8.5 8.5M10 6H6.5a2 2 0 0 0-2 2v9.5a2 2 0 0 0 2 2H16a2 2 0 0 0 2-2V14" /></Svg>,
  Edit: (p: Props) => <Svg {...p}><path d="M4.5 19.5l3.8-.8L19 8l-3-3L5.3 15.7zM14 7l3 3" /></Svg>,
  Person: (p: Props) => <Svg {...p}><circle cx="12" cy="8.5" r="3.6" /><path d="M4.5 19.5c1-3.6 4-5.3 7.5-5.3s6.5 1.7 7.5 5.3" /></Svg>,
  People: (p: Props) => <Svg {...p}><circle cx="9" cy="8.5" r="3.2" /><path d="M2.8 19c.8-3.2 3.3-4.8 6.2-4.8s5.4 1.6 6.2 4.8M15.5 5.6a3.2 3.2 0 0 1 0 5.8M17.5 14.6c1.9.5 3.2 1.9 3.8 4.4" /></Svg>,
  Search: (p: Props) => <Svg {...p}><circle cx="10.5" cy="10.5" r="6" /><path d="M15 15l5 5" /></Svg>,
  Sparkle: (p: Props) => <Svg {...p}><path d="M11 3.5l1.8 5.2 5.2 1.8-5.2 1.8L11 17.5l-1.8-5.2L4 10.5l5.2-1.8zM18.5 15.5l.8 2.2 2.2.8-2.2.8-.8 2.2-.8-2.2-2.2-.8 2.2-.8z" /></Svg>,
  Hide: (p: Props) => <Svg {...p}><path d="M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6zM4 4l16 16" /><circle cx="12" cy="12" r="2.6" /></Svg>,
  Merge: (p: Props) => <Svg {...p}><path d="M5 4.5v3c0 3 7 3.5 7 7.5v4.5M19 4.5v3c0 3-7 3.5-7 7.5M9.5 17l2.5 2.5 2.5-2.5" /></Svg>,
  Remove: (p: Props) => <Svg {...p}><circle cx="12" cy="12" r="8.5" /><path d="M8 12h8" /></Svg>,
};
