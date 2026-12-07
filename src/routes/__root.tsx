import { createRootRoute, Outlet } from "@tanstack/react-router";
import { AppShell } from "@/components/AppShell";
import { FirstRunWizardGate } from "@/components/FirstRunWizard";

export const Route = createRootRoute({
  component: () => (
    <AppShell>
      <FirstRunWizardGate />
      <Outlet />
    </AppShell>
  ),
});
