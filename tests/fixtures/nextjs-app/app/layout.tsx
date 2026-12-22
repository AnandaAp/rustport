import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "Field Notes",
  description: "Short notes from the workshop floor.",
};

export default function RootLayout({
  children,
}: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="en">
      <body>
        <nav className="topbar">
          <a href="/">Field Notes</a>
          <a href="/about">About</a>
        </nav>
        {children}
      </body>
    </html>
  );
}
