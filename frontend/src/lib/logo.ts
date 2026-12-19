export function logoUrl(logo: string | null | undefined): string | null {
  return logo && (logo.startsWith("http") || logo.startsWith("/")) ? logo : null;
}
