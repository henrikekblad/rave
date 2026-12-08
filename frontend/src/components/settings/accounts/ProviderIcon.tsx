import { Mail } from "lucide-react";
import { cn } from "@/lib/utils";
import { GoogleIcon } from "@/components/shared/GoogleIcon";
import type { Provider } from "./model";

/** The account's provider: Google's G, Microsoft's squares, or a letter. */
export function ProviderIcon({ provider, className }: { provider: Provider; className?: string }) {
  return (
    <span
      aria-hidden
      data-provider={provider}
      className={cn(
        "flex size-10 shrink-0 items-center justify-center rounded-full border border-border bg-background",
        provider === "generic" && "bg-primary/10 text-primary",
        className,
      )}
    >
      {provider === "google" ? (
        <GoogleIcon className="size-5" />
      ) : provider === "microsoft" ? (
        <svg viewBox="0 0 22 22" className="size-4.5">
          <path fill="#F25022" d="M0 0h10v10H0z" />
          <path fill="#7FBA00" d="M12 0h10v10H12z" />
          <path fill="#00A4EF" d="M0 12h10v10H0z" />
          <path fill="#FFB900" d="M12 12h10v10H12z" />
        </svg>
      ) : (
        <Mail className="size-5" />
      )}
    </span>
  );
}
