import '../../../../docs/design/universal-language-v2-ios/universal.css';
import { mount } from 'svelte';
import Home from './features/home/Home.svelte';

mount(Home, { target: document.getElementById('app') });
