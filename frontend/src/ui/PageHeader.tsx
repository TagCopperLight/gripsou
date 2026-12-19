import type { ReactNode } from "react";

type PageHeaderProps = {
  title: string;
  children?: ReactNode;
};

export function PageHeader({ title, children }: PageHeaderProps) {
  return (
    <div className="flex flex-wrap md:h-10 content-center items-center justify-between gap-3 pb-2">
      <h1 className="text-2xl font-bold">{title}</h1>
      {children}
    </div>
  );
}
