import { describe, expect, it } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { http, HttpResponse } from 'msw';
import { server } from '@/testing/mocks/server';

import { renderWithProviders } from '@/testing/test-utils';
import { Component as Priorities } from './priorities';

describe('Priorities', () => {
  it('groups priorities by department goal and filters Active/Done', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Priorities />, { route: '/priorities' });
    expect(await screen.findByRole('region', { name: 'Developer velocity' })).toBeInTheDocument();
    expect(screen.getByText('Reduce CI time by 30%')).toBeInTheDocument();
    expect(screen.queryByText('Quota alerts rollout')).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'No goal' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^Done/ }));
    expect(await screen.findByText('Quota alerts rollout')).toBeInTheDocument();
    expect(screen.queryByText('Reduce CI time by 30%')).not.toBeInTheDocument();
  });

  it('reopens a completed goal', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Priorities />, { route: '/priorities' });
    const goal = await screen.findByRole('region', { name: 'Developer velocity' });
    await user.click(within(goal).getByRole('button', { name: 'Complete goal' }));
    await waitFor(() => expect(screen.queryByRole('region', { name: 'Developer velocity' })).not.toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: /^Done/ }));
    await user.click(within(await screen.findByRole('region', { name: 'Developer velocity' })).getByRole('button', { name: 'Reopen goal' }));
    await user.click(screen.getByRole('button', { name: /^Active/ }));
    // The reopened goal shows under Active although its only priority stays completed.
    const reopened = await screen.findByRole('region', { name: 'Developer velocity' });
    expect(within(reopened).getByRole('button', { name: 'Complete goal' })).toBeInTheDocument();
    expect(within(reopened).getByText('No priorities in this view')).toBeInTheDocument();
  });

  it('moves a done priority back to Active when an update reports progress', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Priorities />, { route: '/priorities?show=done' });
    await user.click(await screen.findByText('Quota alerts rollout'));
    const drawer = await screen.findByRole('dialog');
    const form = within(drawer).getByRole('button', { name: 'Post update' }).closest('form')!;
    await user.selectOptions(within(form).getByLabelText('Status'), 'progressing');
    await user.type(within(drawer).getByRole('textbox', { name: 'Update' }), 'Picked back up');
    await user.click(within(drawer).getByRole('button', { name: 'Post update' }));
    await user.keyboard('{Escape}');

    await user.click(screen.getByRole('button', { name: /^Active/ }));
    expect(await within(screen.getByRole('region', { name: 'Platform reliability' })).findByText('Quota alerts rollout')).toBeInTheDocument();
  });

  it('shows the import result list', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Priorities />, { route: '/priorities' });
    await user.click(await screen.findByRole('button', { name: 'Import from Lattice' }));
    const dlg = await screen.findByRole('dialog');
    await user.upload(within(dlg).getByLabelText('Lattice CSV'), new File(['title\nA'], 'p.csv', { type: 'text/csv' }));
    await user.click(within(dlg).getByRole('button', { name: 'Import' }));
    expect(await within(dlg).findByText(/2 created · 1 updated · 1 skipped/)).toBeInTheDocument();
    expect(within(dlg).getByText('Row 5: missing title')).toBeInTheDocument();
  });

  it('is read-only for past cycles', async () => {
    renderWithProviders(<Priorities />, { route: '/priorities', readOnly: true });
    await screen.findByText('Reduce CI time by 30%');
    expect(screen.queryByRole('button', { name: '+ Priority' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Complete goal' })).not.toBeInTheDocument();
  });

  it('shows an error state', async () => {
    server.use(http.get('/api/v1/priorities', () => HttpResponse.json({ error: { code: 'internal', message: 'Down' } }, { status: 500 })));
    renderWithProviders(<Priorities />, { route: '/priorities' });
    expect(await screen.findByText('Down')).toBeInTheDocument();
  });
});
