import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '@/lib/api-client';
import type { Archive, ContentFormat, ReviewResponse, ReviewSection } from '@/types/api/models';

export const reviewKeys = { review: (cycleId: number) => ['review', cycleId] as const, archive: (cycleId: number) => ['archive', cycleId] as const };

export const useReview = (cycleId: number | null) =>
  useQuery({ queryKey: reviewKeys.review(cycleId ?? 0), queryFn: ({ signal }) => api<ReviewResponse>(`/cycles/${cycleId}/review`, { signal }), enabled: cycleId != null });

export const useArchive = (cycleId: number | null) =>
  useQuery({ queryKey: reviewKeys.archive(cycleId ?? 0), queryFn: ({ signal }) => api<Archive>(`/cycles/${cycleId}/archive`, { signal }), enabled: cycleId != null });

export function useSaveSection(cycleId: number) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, content, content_format }: { slug: string; content: string; content_format: ContentFormat }) =>
      api<ReviewSection>(`/cycles/${cycleId}/review/${slug}`, { method: 'PUT', body: { content, content_format } }),
    // Patch the cache instead of refetching: a refetch would not change the editor but would flicker status pills.
    onSuccess: (saved) =>
      qc.setQueryData<ReviewResponse>(reviewKeys.review(cycleId), (old) => old && { ...old, sections: old.sections.map((s) => (s.slug === saved.slug ? saved : s)) }),
  });
}

export function useSaveNotes(cycleId: number) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ slug, notes }: { slug: string; notes: string }) =>
      api<ReviewSection>(`/cycles/${cycleId}/review/${slug}/notes`, { method: 'PUT', body: { notes } }),
    // Only the notes change; keep the cached section text, which the editor may be ahead of.
    onSuccess: (saved) =>
      qc.setQueryData<ReviewResponse>(reviewKeys.review(cycleId), (old) => old && { ...old, sections: old.sections.map((s) => (s.slug === saved.slug ? { ...s, notes: saved.notes } : s)) }),
  });
}

/** `notes` is what the notes field holds right now, so a draft never waits for the notes save. */
export const useDraftSection = (cycleId: number) =>
  useMutation({ mutationFn: ({ slug, goal_ids, notes }: { slug: string; goal_ids: number[]; notes: string }) => api<{ markdown: string }>(`/cycles/${cycleId}/review/${slug}/draft`, { method: 'POST', body: { goal_ids, notes } }) });
