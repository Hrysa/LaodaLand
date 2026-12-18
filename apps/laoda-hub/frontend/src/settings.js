import '../../../../docs/design/universal-language-v2-ios/universal.css';
import { mount } from 'svelte';
import Settings from './features/settings/Settings.svelte';

mount(Settings, { target: document.getElementById('app') });
