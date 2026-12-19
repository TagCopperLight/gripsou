import { useEffect } from "react";
import { useIsMutating, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "./client";
import type { CompleteConnectionReq, ProviderGroup } from "./wire";
import { keys } from "./keys";
import { watchQuery } from "./watch";
import {
  afterConnectFailed,
  afterConnectionDeleted,
  afterSyncFinished,
  afterSyncRequested,
} from "./invalidate";
import { anySyncing, syncFinished } from "../lib/connectionState";

export function useConnections() {
  const qc = useQueryClient();
  useEffect(
    () => watchQuery<ProviderGroup[]>(qc, keys.connections(), (prev, next) => {
      if (syncFinished(prev, next)) void afterSyncFinished(qc);
    }),
    [qc],
  );
  return useQuery({
    queryKey: keys.connections(),
    staleTime: 10_000,
    queryFn: ({ signal }) => api("GET /connections", { signal }),
    refetchInterval: (query) =>
      anySyncing(query.state.data) ? 2000 : 30_000,
  });
}

export function useSyncConnection() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api("POST /connections/:id/sync", { params: { id } }),
    onSuccess: () => afterSyncRequested(qc),
  });
}

export function useManageConnection() {
  return useMutation({
    mutationFn: (id: string) => api("POST /connections/:id/manage", { params: { id } }),
  });
}

const SYNC_ALL = ["syncAll"];

export function useSyncAll() {
  const qc = useQueryClient();
  return useMutation({
    mutationKey: SYNC_ALL,
    mutationFn: () => api("POST /sync"),
    onSuccess: () => afterSyncRequested(qc),
  });
}

export function useSyncAllPending() {
  return useIsMutating({ mutationKey: SYNC_ALL }) > 0;
}

export function useEnabledProviders() {
  return useQuery({
    queryKey: keys.providersEnabled(),
    staleTime: 5 * 60_000,
    queryFn: ({ signal }) => api("GET /providers/enabled", { signal }),
  });
}

export function useInitConnection() {
  return useMutation({
    mutationFn: (providerKey: string) =>
      api("POST /connections/init", { body: { providerKey } }),
  });
}

export function useCompleteConnection() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ connectionId, params }: CompleteConnectionReq) =>
      api("POST /connections/complete", { body: { connectionId, params } }),
    onSuccess: () => afterSyncRequested(qc),
    onError: () => afterConnectFailed(qc),
  });
}

export function useDeleteConnection() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => api("DELETE /connections/:id", { params: { id } }),
    onSuccess: () => afterConnectionDeleted(qc),
  });
}
