import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { http, HttpResponse } from 'msw';
import { server } from '@/testing/mocks/server';
import { renderWithProviders } from '@/testing/test-utils';

import { Component as Logbook } from './logbook';

const seen: URL[] = [];
const spy = () => {
  seen.length = 0;
  server.use(http.get('/api/v1/entries', ({ request }) => { seen.push(new URL(request.url)); return undefined; }));
};

describe('Logbook', () => {
  it('lists entries with day groups and a total', async () => {
    renderWithProviders(<Logbook />, { route: '/logbook' });
    expect(await screen.findByText('Merged runner autoscaling')).toBeInTheDocument();
    expect(screen.getByText(/90 of 90 entries/)).toBeInTheDocument();
    expect(screen.getAllByText('Today')[0]).toBeInTheDocument();
  });

  it("shows each entry's priority in its row, and nothing for unassigned entries", async () => {
    renderWithProviders(<Logbook />, { route: '/logbook' });
    const row = (title: string) => screen.getByText(title).closest('.entry') as HTMLElement;
    await screen.findByText('Merged runner autoscaling');
    await waitFor(() => expect(within(row('Merged runner autoscaling')).getByTitle('Priority')).toHaveTextContent('Reduce CI time by 30%'));
    expect(within(row('Add cache warmup job')).getByTitle('Priority')).toHaveTextContent('Ship workspace API v2');
    expect(within(row('Reviewed D281944 Refactor storage layer')).queryByTitle('Priority')).not.toBeInTheDocument();
  });

  it('offers only categories that have entries, including Tickets and Other', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Logbook />, { route: '/logbook' });
    await screen.findByText('Merged runner autoscaling');
    await user.click(screen.getByRole('button', { name: 'More filters' }));
    const select = await screen.findByLabelText('Category');
    await waitFor(() => expect(select.querySelectorAll('option').length).toBeGreaterThan(1));
    const labels = [...select.querySelectorAll('option')].map((o) => o.textContent);
    // The mock data has no learning entries, so Learning is not offered.
    expect(labels).toEqual(['All Categories', 'Code', 'Reviews', 'Tickets', 'Docs', 'Meetings', 'Collaboration', 'Other']);
  });

  it('sends URL filters to the API and debounces search', async () => {
    spy();
    const user = userEvent.setup();
    renderWithProviders(<Logbook />, { route: '/logbook?source=github&priority_id=11' });
    await screen.findByText('Merged runner autoscaling');
    expect(seen.at(-1)!.searchParams.get('source')).toBe('github');
    expect(seen.at(-1)!.searchParams.get('priority_id')).toBe('11');
    expect(seen.at(-1)!.searchParams.get('cycle_id')).toBe('2');

    await user.type(screen.getByLabelText('Search entries'), 'quota');
    await waitFor(() => expect(seen.at(-1)!.searchParams.get('q')).toBe('quota'));
    // One request for the final text, not one per keystroke.
    expect(seen.filter((u) => u.searchParams.get('q')).length).toBe(1);
  });

  it('loads further pages with a cursor', async () => {
    spy();
    const user = userEvent.setup();
    renderWithProviders(<Logbook />, { route: '/logbook' });
    await screen.findByText('Merged runner autoscaling');
    const rows = () => document.querySelectorAll('.entry').length;
    expect(rows()).toBe(50);
    await user.click(await screen.findByRole('button', { name: 'Load more' }));
    await waitFor(() => expect(seen.some((u) => u.searchParams.get('cursor') === '50')).toBe(true));
    await waitFor(() => expect(rows()).toBe(90));
    expect(screen.queryByRole('button', { name: 'Load more' })).not.toBeInTheDocument();
  });

  it('hides mutations in a past cycle', async () => {
    renderWithProviders(<Logbook />, { route: '/logbook', readOnly: true });
    await screen.findByText(/entries/);
    expect(screen.queryByRole('button', { name: '+ Log entry' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Bulk edit' })).not.toBeInTheDocument();
  });

  it('confirms bulk deletion and retries only the entries left after a failure', async () => {
    const attempts: string[] = [];
    let failSecondDelete!: () => void;
    const secondDelete = new Promise<void>((resolve) => { failSecondDelete = resolve; });
    server.use(http.delete('/api/v1/entries/:id', async ({ params }) => {
      attempts.push(String(params.id));
      if (attempts.length === 2) {
        await secondDelete;
        return HttpResponse.json({ error: { code: 'internal', message: 'Try again' } }, { status: 500 });
      }
      return undefined;
    }));
    const user = userEvent.setup();
    renderWithProviders(<Logbook />, { route: '/logbook?no_priority=true' });
    const first = 'Reviewed D281944 Refactor storage layer';
    await screen.findByText(first);
    await user.click(screen.getByRole('button', { name: 'Bulk edit' }));
    const rows = screen.getAllByRole('checkbox', { name: /^Select / });
    await user.click(screen.getByRole('button', { name: 'Select loaded entries' }));
    expect(rows.every((row) => (row as HTMLInputElement).checked)).toBe(true);
    for (const row of rows.slice(2)) await user.click(row);
    const openDelete = () => user.click(screen.getByRole('button', { name: 'Delete selected' }));
    const confirmDelete = () => user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));

    await openDelete();
    expect(screen.getByRole('dialog', { name: 'Delete 2 entries?' })).toBeInTheDocument();
    expect(attempts).toHaveLength(0);
    await confirmDelete();
    const pending = await screen.findByRole('dialog', { name: 'Delete 2 entries?' });
    await within(pending).findByText('Deleting entries… 1 of 2 processed.');
    expect(within(pending).getByRole('status')).toHaveTextContent('1 of 2 processed');
    expect(within(pending).getByRole('button', { name: 'Cancel' })).toBeDisabled();
    await user.keyboard('{Escape}');
    expect(pending).toBeInTheDocument();
    failSecondDelete();
    await screen.findByText('1 selected');
    expect(attempts).toHaveLength(2);
    await openDelete();
    expect(screen.getByRole('dialog', { name: 'Delete 1 entry?' })).toBeInTheDocument();
    await confirmDelete();

    expect(await screen.findByRole('button', { name: 'Bulk edit' })).toBeInTheDocument();
    expect(attempts).toHaveLength(3);
    expect(attempts[0]).not.toBe(attempts[1]);
    expect(attempts[2]).toBe(attempts[1]);
    await user.click(screen.getByRole('button', { name: 'Clear filters' }));
    expect(await screen.findByText('Merged runner autoscaling')).toBeInTheDocument();
    expect(screen.queryByText(first)).not.toBeInTheDocument();
  });

  it('shows an error state with retry', async () => {
    server.use(http.get('/api/v1/entries', () => HttpResponse.json({ error: { code: 'internal', message: 'Boom' } }, { status: 500 })));
    renderWithProviders(<Logbook />, { route: '/logbook' });
    expect(await screen.findByText('Boom')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });
});
