// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

// https://astro.build/config
export default defineConfig({
	// Published with GitHub Pages: https://openhatos.github.io/ECHeeweb/
	site: 'https://openhatos.github.io',
	base: '/ECHeeweb',
	integrations: [
		starlight({
			title: 'ECHeeweb',
			description:
				'A free, open-source, private web browser for everyday use, web development and automated testing.',
			social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/OpenHATOS/ECHeeweb' }],
			editLink: {
				baseUrl: 'https://github.com/OpenHATOS/ECHeeweb/edit/main/web/',
			},
			sidebar: [
				{
					label: 'Start here',
					items: [{ autogenerate: { directory: 'start' } }],
				},
				{
					label: 'Private browsing guide',
					items: [{ autogenerate: { directory: 'browsing' } }],
				},
				{
					label: 'Developer tools',
					items: [{ autogenerate: { directory: 'devtools' } }],
				},
				{
					label: 'Automation and testing',
					items: [{ autogenerate: { directory: 'automation' } }],
				},
				{
					label: 'Reference',
					items: [{ autogenerate: { directory: 'reference' } }],
				},
			],
		}),
	],
});
